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

    func forget() {
        keychain.delete(Self.account)
        push.delete()
    }
}
