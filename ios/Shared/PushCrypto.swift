import CryptoKit
import Foundation

/// Decrypted push alert: `{"title":…,"body":…,"notice":ID}`. The daemon leaves out
/// `body` unless notice text is opted in (`crates/relay-proto/src/push`).
struct PushAlert: Codable, Equatable {
    let title: String
    let body: String?
    let notice: String?
}

/// ChaCha20-Poly1305 push payloads.
///
/// Payload layout (as `crates/relay-proto/src/push`): `seq (u64 big endian) || ciphertext || tag (16)`;
/// the APNs `c` field is that, base64url.
/// Nonce is `4 zero bytes || seq`. AAD is `ctx("push", room_id, device_id)`.
enum PushCrypto {
    enum Failure: Error, Equatable {
        case tooShort
        case badPlaintext
    }

    static let seqLength = 8
    static let tagLength = 16

    static func open(payload: Data, pushKey: Data, roomId: String, deviceId: String) throws -> (seq: UInt64, alert: PushAlert) {
        guard payload.count >= seqLength + tagLength else { throw Failure.tooShort }
        let seqBytes = Data(payload.prefix(seqLength))
        let seq = seqBytes.reduce(UInt64(0)) { ($0 << 8) | UInt64($1) }
        let combined = nonce(seqBytes) + Data(payload.dropFirst(seqLength))
        let box = try ChaChaPoly.SealedBox(combined: combined)
        let plaintext = try ChaChaPoly.open(box, using: SymmetricKey(data: pushKey), authenticating: aad(roomId, deviceId))
        guard let alert = try? JSONDecoder().decode(PushAlert.self, from: plaintext) else {
            throw Failure.badPlaintext
        }
        return (seq, alert)
    }

    /// The daemon side, kept here for tests.
    static func seal(_ alert: PushAlert, seq: UInt64, pushKey: Data, roomId: String, deviceId: String) throws -> Data {
        let seqBytes = Data((0..<8).reversed().map { UInt8(truncatingIfNeeded: seq >> (UInt64($0) * 8)) })
        let box = try ChaChaPoly.seal(
            try JSONEncoder().encode(alert),
            using: SymmetricKey(data: pushKey),
            nonce: ChaChaPoly.Nonce(data: nonce(seqBytes)),
            authenticating: aad(roomId, deviceId)
        )
        return seqBytes + box.ciphertext + box.tag
    }

    private static func nonce(_ seqBytes: Data) -> Data {
        Data(repeating: 0, count: 4) + seqBytes
    }

    private static func aad(_ roomId: String, _ deviceId: String) -> Data {
        RelayContext.bytes("push", roomId: roomId, Data(deviceId.utf8))
    }
}

/// Rejects a push `seq` that was seen before or is too old to check.
struct ReplayWindow: Codable, Equatable {
    static let size: UInt64 = 128

    private(set) var highest: UInt64 = 0
    private(set) var seen: [UInt64] = []

    /// Returns true and records `seq` when it is new. `seq` 0 is never valid.
    mutating func accept(_ seq: UInt64) -> Bool {
        if seq == 0 { return false }
        if seen.contains(seq) { return false }
        if highest >= Self.size, seq <= highest - Self.size { return false }
        seen.append(seq)
        highest = max(highest, seq)
        if highest >= Self.size {
            let floor = highest - Self.size
            seen.removeAll { $0 <= floor }
        }
        return true
    }
}
