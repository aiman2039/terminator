import CryptoKit
import Foundation

/// Domain separation for every signature, MAC and hash (docs/PHONE_RELAY.md).
enum RelayContext {
    static let prefix = "terminator-relay/v1/"

    /// `"terminator-relay/v1/" + label + 0x00 + room_id + 0x00 + bytes`.
    static func bytes(_ label: String, roomId: String, _ payload: Data = Data()) -> Data {
        var out = Data((prefix + label).utf8)
        out.append(0)
        out.append(Data(roomId.utf8))
        out.append(0)
        out.append(payload)
        return out
    }

    /// `base64url(SHA-256(pub)[0..16])`: room id for a daemon key, device id for a device key.
    static func shortId(publicKey: Data) -> String {
        Base64URL.encode(Data(SHA256.hash(data: publicKey).prefix(16)))
    }
}
