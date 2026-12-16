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

/// Saves the pairing in the app's keychain and the push secrets in the shared group.
struct PairingStore {
    private static let account = "pairing"
    private let keychain = KeychainStore(service: "terminator-remote.pairing", accessGroup: nil)
    private let push = PushSecretsStore()

    func load() -> Pairing? {
        keychain.read(Self.account).flatMap { try? JSONDecoder().decode(Pairing.self, from: $0) }
    }

    func save(_ pairing: Pairing, pushKey: Data) throws {
        try keychain.write(JSONEncoder().encode(pairing), account: Self.account)
        try push.save(PushSecrets(roomId: pairing.roomId, deviceId: pairing.deviceId, pushKey: pushKey))
    }

    /// Saves the block; the push secrets are deleted so no alert is decrypted.
    func block(_ pairing: Pairing) throws {
        try keychain.write(JSONEncoder().encode(pairing), account: Self.account)
        push.delete()
    }

    func forget() {
        keychain.delete(Self.account)
        push.delete()
    }
}
