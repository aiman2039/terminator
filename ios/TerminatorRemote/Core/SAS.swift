import CryptoKit
import Foundation

/// Short authentication string shown on both screens while pairing.
enum SAS {
    /// `u32 (big endian) from SHA-256(ctx("sas", room_id, h))[0..4] mod 1_000_000`, 6 digits.
    static func code(roomId: String, handshakeHash: Data) -> String {
        let digest = SHA256.hash(data: RelayContext.bytes("sas", roomId: roomId, handshakeHash))
        let value = digest.prefix(4).reduce(UInt32(0)) { ($0 << 8) | UInt32($1) }
        let code = String(value % 1_000_000)
        return String(repeating: "0", count: 6 - code.count) + code
    }
}
