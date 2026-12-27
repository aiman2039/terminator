import Foundation

/// The paired computer, saved after the desktop approves.
struct Pairing: Codable, Equatable {
    let relayURL: URL
    let roomId: String
    /// SHA-256 of the daemon's SEC1 public key, pinned from the QR code.
    let daemonFingerprint: Data
    let deviceId: String
    let deviceName: String
    /// Secure Enclave key handle (`dataRepresentation`).
    let keyBlob: Data
    let pairedAt: Date
    /// Set when the computer's key changed or this iPhone was removed. The app
    /// then never connects again; only Forget pairing clears it.
    var blocked: PairingBlock? = nil

    var socketURL: URL {
        PairingLink.socketURL(relay: relayURL, roomId: roomId)
    }
}

/// The paired computers: one keychain item per computer (`pairing.<roomId>`,
/// app only) and an index of room ids. Each computer has its own Secure
/// Enclave key and push secrets.
struct HostStore {
    static let legacyAccount = "pairing"
    static let indexAccount = "pairings"

    private let keychain: SecretStore
    private let push: PushSecretsStore

    init(
        keychain: SecretStore = KeychainStore(
            service: "terminator-remote.pairing",
            accessGroup: nil,
            accessibility: KeychainAccessibility.pairing
        ),
        push: PushSecretsStore = PushSecretsStore()
    ) {
        self.keychain = keychain
        self.push = push
    }

    static func account(_ roomId: String) -> String {
        "pairing." + roomId
    }

    /// All computers, in pairing order. Moves an old single pairing first.
    func loadAll() -> [Pairing] {
        migrateLegacy()
        return index().compactMap(load)
    }

    func load(_ roomId: String) -> Pairing? {
        keychain.read(Self.account(roomId)).flatMap { try? JSONDecoder().decode(Pairing.self, from: $0) }
    }

    /// Saves a new or paired-again computer and its push secrets. The pairing
    /// index is written last, so a failed save never lists a half-paired computer,
    /// and a rollback removes or restores only what this save touched.
    func save(_ pairing: Pairing, pushKey: Data) throws {
        let previousPairing = load(pairing.roomId)
        let previousPush = push.load(roomId: pairing.roomId)
        do {
            try push.save(PushSecrets(roomId: pairing.roomId, deviceId: pairing.deviceId, pushKey: pushKey))
        } catch {
            if let previousPush {
                try? push.save(previousPush)
            } else {
                push.delete(roomId: pairing.roomId)
            }
            throw error
        }
        do {
            try write(pairing)
        } catch {
            if let previousPush {
                try? push.save(previousPush)
            } else {
                push.delete(roomId: pairing.roomId)
            }
            if let previousPairing {
                try? keychain.write(JSONEncoder().encode(previousPairing), account: Self.account(pairing.roomId))
            } else {
                keychain.delete(Self.account(pairing.roomId))
            }
            throw error
        }
    }

    /// The user's name for this computer, or nil.
    func name(_ roomId: String) -> String? {
        push.name(roomId: roomId)
    }

    func setName(_ name: String?, for roomId: String) throws {
        try push.setName(name, roomId: roomId)
    }

    func forget(_ roomId: String) {
        keychain.delete(Self.account(roomId))
        push.delete(roomId: roomId)
        let rooms = index().filter { $0 != roomId }
        try? keychain.write(JSONEncoder().encode(rooms), account: Self.indexAccount)
    }

    private func write(_ pairing: Pairing) throws {
        try keychain.write(JSONEncoder().encode(pairing), account: Self.account(pairing.roomId))
        var rooms = index()
        if !rooms.contains(pairing.roomId) {
            rooms.append(pairing.roomId)
            try keychain.write(JSONEncoder().encode(rooms), account: Self.indexAccount)
        }
    }

    private func index() -> [String] {
        keychain.read(Self.indexAccount).flatMap { try? JSONDecoder().decode([String].self, from: $0) } ?? []
    }

    private func migrateLegacy() {
        guard let data = keychain.read(Self.legacyAccount) else { return }
        if let old = try? JSONDecoder().decode(Pairing.self, from: data), load(old.roomId) == nil {
            try? write(old)
        }
        push.migrateLegacy()
        keychain.delete(Self.legacyAccount)
    }
}
