import Foundation

/// Base64url without padding, as the relay wire uses for all binary values.
enum Base64URL {
    static func encode(_ data: Data) -> String {
        data.base64EncodedString()
            .replacingOccurrences(of: "+", with: "-")
            .replacingOccurrences(of: "/", with: "_")
            .replacingOccurrences(of: "=", with: "")
    }

    /// Returns nil for text that is not strict base64url without padding.
    static func decode(_ text: String) -> Data? {
        if text.contains(where: { $0 == "+" || $0 == "/" || $0 == "=" }) {
            return nil
        }
        var standard = text
            .replacingOccurrences(of: "-", with: "+")
            .replacingOccurrences(of: "_", with: "/")
        switch standard.count % 4 {
        case 0: break
        case 1: return nil
        case let rest: standard += String(repeating: "=", count: 4 - rest)
        }
        return Data(base64Encoded: standard)
    }
}
