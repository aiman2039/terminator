import Foundation
import Security

/// Generic-password items in one keychain service, optionally in a shared access group.
struct KeychainStore {
    enum Failure: Error, Equatable {
        case status(OSStatus)
    }

    let service: String
    let accessGroup: String?

    func read(_ account: String) -> Data? {
        var query = base(account)
        query[kSecReturnData as String] = true
        query[kSecMatchLimit as String] = kSecMatchLimitOne
        var result: CFTypeRef?
        guard SecItemCopyMatching(query as CFDictionary, &result) == errSecSuccess else { return nil }
        return result as? Data
    }

    func write(_ data: Data, account: String) throws {
        let update = [kSecValueData as String: data] as CFDictionary
        let status = SecItemUpdate(base(account) as CFDictionary, update)
        if status == errSecSuccess { return }
        guard status == errSecItemNotFound else { throw Failure.status(status) }
        var add = base(account)
        add[kSecValueData as String] = data
        add[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
        let added = SecItemAdd(add as CFDictionary, nil)
        guard added == errSecSuccess else { throw Failure.status(added) }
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

    init(bundle: Bundle = .main) {
        let group = bundle.object(forInfoDictionaryKey: Self.groupInfoKey) as? String
        keychain = KeychainStore(service: "terminator-remote.push", accessGroup: group)
    }

    init(store: SecretStore) {
        keychain = store
    }

    static func account(_ roomId: String) -> String {
        "push." + roomId
    }

    /// The secrets of the computer with this room id. An old single item is
    /// used only when its room id is the same.
    func load(roomId: String) -> PushSecrets? {
        if let data = keychain.read(Self.account(roomId)) {
            return try? JSONDecoder().decode(PushSecrets.self, from: data)
        }
        return legacy().flatMap { $0.roomId == roomId ? $0 : nil }
    }

    /// The old single item, if there is one.
    func legacy() -> PushSecrets? {
        keychain.read(Self.legacyAccount).flatMap { try? JSONDecoder().decode(PushSecrets.self, from: $0) }
    }

    /// Room ids with push secrets (the extension reads this list).
    func rooms() -> [String] {
        var rooms = storedRooms()
        if let old = legacy(), !rooms.contains(old.roomId) { rooms.append(old.roomId) }
        return rooms
    }

    private func storedRooms() -> [String] {
        keychain.read(Self.indexAccount).flatMap { try? JSONDecoder().decode([String].self, from: $0) } ?? []
    }

    func save(_ secrets: PushSecrets) throws {
        try keychain.write(JSONEncoder().encode(secrets), account: Self.account(secrets.roomId))
        var rooms = storedRooms()
        if !rooms.contains(secrets.roomId) {
            rooms.append(secrets.roomId)
            try keychain.write(JSONEncoder().encode(rooms), account: Self.indexAccount)
        }
    }

    func delete(roomId: String) {
        keychain.delete(Self.account(roomId))
        if legacy()?.roomId == roomId { keychain.delete(Self.legacyAccount) }
        let rooms = storedRooms().filter { $0 != roomId }
        try? keychain.write(JSONEncoder().encode(rooms), account: Self.indexAccount)
    }

    /// Moves the old single item to its per-room item.
    func migrateLegacy() {
        guard let old = legacy() else { return }
        if keychain.read(Self.account(old.roomId)) == nil { try? save(old) }
        keychain.delete(Self.legacyAccount)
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
