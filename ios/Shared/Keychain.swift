import Foundation
import Security

enum KeychainAccessibility {
    /// Pairings are needed only while the app is unlocked by the user.
    static var pairing: CFString { kSecAttrAccessibleWhenUnlockedThisDeviceOnly }
    /// Push secrets are read by the notification extension after a background
    /// unlock (for example before the first unlock after a reboot completes
    /// in the background), so they stay after-first-unlock.
    static var push: CFString { kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly }
}

/// Generic-password items in one keychain service, optionally in a shared access group.
struct KeychainStore {
    enum Failure: Error, Equatable, LocalizedError {
        case status(OSStatus)

        var errorDescription: String? {
            switch self {
            case let .status(status):
                return "Keychain error \(status)."
            }
        }
    }

    let service: String
    let accessGroup: String?
    let accessibility: CFString

    init(
        service: String,
        accessGroup: String?,
        accessibility: CFString = KeychainAccessibility.push
    ) {
        self.service = service
        self.accessGroup = accessGroup
        self.accessibility = accessibility
    }

    func read(_ account: String) -> Data? {
        var query = base(account)
        query[kSecReturnData as String] = true
        query[kSecMatchLimit as String] = kSecMatchLimitOne
        var result: CFTypeRef?
        guard SecItemCopyMatching(query as CFDictionary, &result) == errSecSuccess else { return nil }
        return result as? Data
    }

    func write(_ data: Data, account: String) throws {
        // Update only the data. iOS rejects an update that changes
        // kSecAttrAccessible, so items written by an older version with a
        // different class must not make every later write fail.
        let update = [kSecValueData as String: data] as CFDictionary
        let status = SecItemUpdate(base(account) as CFDictionary, update)
        if status == errSecSuccess {
            migrateAccessibility(account, data: data)
            return
        }
        guard status == errSecItemNotFound else { throw Failure.status(status) }
        var add = base(account)
        add[kSecValueData as String] = data
        add[kSecAttrAccessible as String] = accessibility
        let added = SecItemAdd(add as CFDictionary, nil)
        guard added == errSecSuccess else { throw Failure.status(added) }
    }

    /// Adds the item only when no item with this account exists. Used for
    /// the cross-process push lock.
    func addIfAbsent(_ data: Data, account: String) -> Bool {
        var add = base(account)
        add[kSecValueData as String] = data
        add[kSecAttrAccessible as String] = accessibility
        return SecItemAdd(add as CFDictionary, nil) == errSecSuccess
    }

    /// Rewrites an older item's accessibility class without changing its data.
    /// Best effort: it never throws, and a failed re-add restores the old item.
    func migrateAccessibility(_ account: String, data: Data) {
        var lookup = base(account)
        lookup[kSecReturnAttributes as String] = true
        lookup[kSecMatchLimit as String] = kSecMatchLimitOne
        var result: CFTypeRef?
        guard SecItemCopyMatching(lookup as CFDictionary, &result) == errSecSuccess,
              let attributes = result as? [String: Any],
              let current = attributes[kSecAttrAccessible as String] as? String,
              current != (accessibility as String) else { return }
        var query = base(account)
        if let group = attributes[kSecAttrAccessGroup as String] as? String {
            query[kSecAttrAccessGroup as String] = group
        }
        // Updating accessibility together with the data works on some iOS
        // versions; where it returns errSecParam, delete and re-add the same
        // item instead. Never delete when the item is merely unavailable.
        let update = [
            kSecValueData as String: data,
            kSecAttrAccessible as String: accessibility,
        ] as CFDictionary
        let status = SecItemUpdate(query as CFDictionary, update)
        if status == errSecSuccess { return }
        guard status == errSecParam else { return }
        guard SecItemDelete(query as CFDictionary) == errSecSuccess else { return }
        var add = query
        add[kSecValueData as String] = data
        add[kSecAttrAccessible as String] = accessibility
        if SecItemAdd(add as CFDictionary, nil) != errSecSuccess {
            var restore = query
            restore[kSecValueData as String] = data
            restore[kSecAttrAccessible as String] = current
            _ = SecItemAdd(restore as CFDictionary, nil)
        }
    }

    @discardableResult
    func delete(_ account: String) -> Bool {
        let status = SecItemDelete(base(account) as CFDictionary)
        return status == errSecSuccess || status == errSecItemNotFound
    }

    private func base(_ account: String) -> [String: Any] {
        var query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
        ]
        if let accessGroup { query[kSecAttrAccessGroup as String] = accessGroup }
        return query
    }
}

/// Cross-process lock for push secrets (the app and the notification
/// extension share the keychain group). A keychain item acts as the mutex.
protocol PushLock {
    func withLock<T>(_ body: () throws -> T) throws -> T
}

final class ThreadPushLock: PushLock {
    private let lock = NSRecursiveLock()

    func withLock<T>(_ body: () throws -> T) throws -> T {
        lock.lock()
        defer { lock.unlock() }
        return try body()
    }
}

/// Atomic add/delete of a keychain item in the shared group. A crashed
/// holder's stale item is taken over after `staleAfter` seconds.
final class KeychainPushLock: PushLock {
    static let account = "push.lock"
    static let staleAfter: TimeInterval = 10
    static let wait: TimeInterval = 2

    private let keychain: KeychainStore

    init(bundle: Bundle = .main) {
        let group = bundle.object(forInfoDictionaryKey: PushSecretsStore.groupInfoKey) as? String
        keychain = KeychainStore(
            service: "terminator-remote.push.lock",
            accessGroup: group,
            accessibility: KeychainAccessibility.push
        )
    }

    func withLock<T>(_ body: () throws -> T) throws -> T {
        let deadline = Date().addingTimeInterval(Self.wait)
        while true {
            let stamp = String(Date().timeIntervalSince1970)
            if keychain.addIfAbsent(Data(stamp.utf8), account: Self.account) {
                break
            }
            if let data = keychain.read(Self.account),
               let text = String(data: data, encoding: .utf8),
               let at = TimeInterval(text),
               Date().timeIntervalSince1970 - at > Self.staleAfter {
                keychain.delete(Self.account)
                continue
            }
            if Date() >= deadline {
                throw KeychainStore.Failure.status(errSecDuplicateItem)
            }
            usleep(5_000)
        }
        defer { keychain.delete(Self.account) }
        return try body()
    }
}

/// What the notification service extension needs to decrypt a push.
struct PushSecrets: Codable, Equatable {
    let roomId: String
    let deviceId: String
    let pushKey: Data
    var replay = ReplayWindow()
}

/// Read, write and delete of small secrets by account (the keychain, or memory in tests).
protocol SecretStore {
    func read(_ account: String) -> Data?
    func write(_ data: Data, account: String) throws
    /// Deletes the item. Returns false when the store could not confirm the
    /// item is gone.
    @discardableResult
    func delete(_ account: String) -> Bool
}

extension KeychainStore: SecretStore {}

/// Push secrets in the keychain group shared by the app and the extension,
/// one item per computer (`push.<roomId>`).
struct PushSecretsStore {
    /// Info.plist key that holds `$(AppIdentifierPrefix)<bundle id>.shared`.
    static let groupInfoKey = "TRKeychainGroup"
    /// The one item of an app version that knew only one computer.
    static let legacyAccount = "push"
    static let indexAccount = "push.rooms"

    private let keychain: SecretStore
    private let lock: PushLock

    init(bundle: Bundle = .main) {
        let group = bundle.object(forInfoDictionaryKey: Self.groupInfoKey) as? String
        keychain = KeychainStore(
            service: "terminator-remote.push",
            accessGroup: group,
            accessibility: KeychainAccessibility.push
        )
        lock = KeychainPushLock(bundle: bundle)
    }

    init(store: SecretStore, lock: PushLock = ThreadPushLock()) {
        keychain = store
        self.lock = lock
    }

    static func account(_ roomId: String) -> String {
        "push." + roomId
    }

    /// The secrets of the computer with this room id. An old single item is
    /// used only when its room id is the same.
    func load(roomId: String) -> PushSecrets? {
        try? lock.withLock { loadUnlocked(roomId: roomId) }
    }

    private func loadUnlocked(roomId: String) -> PushSecrets? {
        if let data = keychain.read(Self.account(roomId)) {
            return try? JSONDecoder().decode(PushSecrets.self, from: data)
        }
        return legacyUnlocked().flatMap { $0.roomId == roomId ? $0 : nil }
    }

    /// The old single item, if there is one.
    func legacy() -> PushSecrets? {
        try? lock.withLock { legacyUnlocked() }
    }

    private func legacyUnlocked() -> PushSecrets? {
        keychain.read(Self.legacyAccount).flatMap { try? JSONDecoder().decode(PushSecrets.self, from: $0) }
    }

    /// Room ids with push secrets (the extension reads this list).
    func rooms() -> [String] {
        (try? lock.withLock { roomsUnlocked() }) ?? []
    }

    private func roomsUnlocked() -> [String] {
        var rooms = storedRoomsUnlocked()
        if let old = legacyUnlocked(), !rooms.contains(old.roomId) { rooms.append(old.roomId) }
        return rooms
    }

    private func storedRoomsUnlocked() -> [String] {
        keychain.read(Self.indexAccount).flatMap { try? JSONDecoder().decode([String].self, from: $0) } ?? []
    }

    func save(_ secrets: PushSecrets) throws {
        try lock.withLock { try saveUnlocked(secrets) }
    }

    private func saveUnlocked(_ secrets: PushSecrets) throws {
        try keychain.write(JSONEncoder().encode(secrets), account: Self.account(secrets.roomId))
        var rooms = storedRoomsUnlocked()
        if !rooms.contains(secrets.roomId) {
            rooms.append(secrets.roomId)
            try keychain.write(JSONEncoder().encode(rooms), account: Self.indexAccount)
        }
    }

    func delete(roomId: String) {
        try? lock.withLock { deleteUnlocked(roomId: roomId) }
    }

    /// The user's name for this computer (`ComputerName`), if there is one.
    func name(roomId: String) -> String? {
        keychain.read(Self.nameAccount(roomId))
            .flatMap { String(data: $0, encoding: .utf8) }
            .flatMap(ComputerName.clean)
    }

    /// Saves the cleaned name, or removes it when nothing is left.
    func setName(_ name: String?, roomId: String) throws {
        if let name = name.flatMap(ComputerName.clean) {
            try keychain.write(Data(name.utf8), account: Self.nameAccount(roomId))
        } else {
            keychain.delete(Self.nameAccount(roomId))
        }
    }

    private func deleteUnlocked(roomId: String) {
        keychain.delete(Self.account(roomId))
        keychain.delete(Self.nameAccount(roomId))
        if legacyUnlocked()?.roomId == roomId { keychain.delete(Self.legacyAccount) }
        let rooms = storedRoomsUnlocked().filter { $0 != roomId }
        try? keychain.write(JSONEncoder().encode(rooms), account: Self.indexAccount)
    }

    /// Moves the old single item to its per-room item.
    func migrateLegacy() {
        try? lock.withLock {
            guard let old = legacyUnlocked() else { return }
            if keychain.read(Self.account(old.roomId)) == nil { try? saveUnlocked(old) }
            keychain.delete(Self.legacyAccount)
        }
    }

    /// Runs `body` under the cross-process lock with the room's current
    /// secrets; saves only when `body` returns true. Concurrent pushes or an
    /// app delete cannot race the load/accept/save.
    func update(roomId: String, _ body: (inout PushSecrets) throws -> Bool) throws -> PushSecrets? {
        try lock.withLock {
            guard var secrets = loadUnlocked(roomId: roomId) else { return nil }
            guard try body(&secrets) else { return nil }
            try saveUnlocked(secrets)
            return secrets
        }
    }
}

/// Picks the computer of one push: the APNs body `r` (room id). A push
/// without `r` (an older relay) uses the only computer, if there is one.
enum PushRouting {
    static func roomId(userInfo: [AnyHashable: Any], known: [String]) -> String? {
        if let room = userInfo["r"] as? String { return known.contains(room) ? room : nil }
        return known.count == 1 ? known.first : nil
    }
}
