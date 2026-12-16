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

    func delete(_ account: String) {
        SecItemDelete(base(account) as CFDictionary)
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

/// Push secrets in the keychain group shared by the app and the extension.
struct PushSecretsStore {
    /// Info.plist key that holds `$(AppIdentifierPrefix)<bundle id>.shared`.
    static let groupInfoKey = "TRKeychainGroup"
    private static let account = "push"

    private let keychain: KeychainStore

    init(bundle: Bundle = .main) {
        let group = bundle.object(forInfoDictionaryKey: Self.groupInfoKey) as? String
        keychain = KeychainStore(service: "terminator-remote.push", accessGroup: group)
    }

    func load() -> PushSecrets? {
        keychain.read(Self.account).flatMap { try? JSONDecoder().decode(PushSecrets.self, from: $0) }
    }

    func save(_ secrets: PushSecrets) throws {
        try keychain.write(JSONEncoder().encode(secrets), account: Self.account)
    }

    func delete() {
        keychain.delete(Self.account)
    }
}
