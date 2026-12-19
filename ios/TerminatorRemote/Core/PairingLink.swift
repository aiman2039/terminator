import CryptoKit
import Foundation

/// `terminator://pair?r=RELAY_URL&room=ROOM_ID&s=B64(S)&fp=B64(SHA-256(daemon_pub))`.
struct PairingLink: Equatable, Hashable {
    enum Failure: Error, Equatable {
        case notPairingLink
        case missing(String)
        case invalid(String)
    }

    let relayURL: URL
    let roomId: String
    let secret: Data
    let daemonFingerprint: Data

    init(relayURL: URL, roomId: String, secret: Data, daemonFingerprint: Data) {
        self.relayURL = relayURL
        self.roomId = roomId
        self.secret = secret
        self.daemonFingerprint = daemonFingerprint
    }

    init(parsing text: String) throws {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard trimmed.utf8.count <= 512 else { throw Failure.invalid("link") }
        guard let parts = URLComponents(string: trimmed),
              parts.scheme?.lowercased() == "terminator",
              parts.host?.lowercased() == "pair"
        else { throw Failure.notPairingLink }
        let items = parts.queryItems ?? []
        func value(_ name: String) throws -> String {
            guard let found = items.first(where: { $0.name == name })?.value, !found.isEmpty else {
                throw Failure.missing(name)
            }
            return found
        }
        relayURL = try Self.relayURL(try value("r"))
        roomId = try value("room")
        guard roomId.count == 22, Base64URL.decode(roomId)?.count == 16 else { throw Failure.invalid("room") }
        guard let secret = Base64URL.decode(try value("s")), secret.count == 32 else { throw Failure.invalid("s") }
        guard let fp = Base64URL.decode(try value("fp")), fp.count == 32 else { throw Failure.invalid("fp") }
        guard Self.roomMatches(roomId, fingerprint: fp) else { throw Failure.invalid("room") }
        self.secret = secret
        daemonFingerprint = fp
    }

    /// `room_id` is the first 16 bytes of `SHA-256(daemon_pub)`, which is the fingerprint.
    static func roomMatches(_ roomId: String, fingerprint: Data) -> Bool {
        fingerprint.count == 32 && Base64URL.encode(fingerprint.prefix(16)) == roomId
    }

    /// `wss://RELAY/v1/rooms/ROOM_ID/ws`.
    var socketURL: URL {
        Self.socketURL(relay: relayURL, roomId: roomId)
    }

    /// `HMAC-SHA256(S, "token")`, sent in the pairing hello.
    var pairingToken: Data {
        Data(HMAC<SHA256>.authenticationCode(for: Data("token".utf8), using: SymmetricKey(data: secret)))
    }

    static func socketURL(relay: URL, roomId: String) -> URL {
        relay.appendingPathComponent("v1")
            .appendingPathComponent("rooms")
            .appendingPathComponent(roomId)
            .appendingPathComponent("ws")
    }

    /// Accepts `wss://` or `https://` (made `wss://`); anything else,
    /// userinfo, query, fragment, `..` path segments or local/link-local
    /// hosts are refused.
    private static func relayURL(_ text: String) throws -> URL {
        guard text.utf8.count <= 512 else { throw Failure.invalid("r") }
        guard var parts = URLComponents(string: text), let host = parts.host, !host.isEmpty else {
            throw Failure.invalid("r")
        }
        switch parts.scheme?.lowercased() {
        case "wss", "https": parts.scheme = "wss"
        default: throw Failure.invalid("r")
        }
        guard parts.user == nil, parts.password == nil,
              parts.query == nil, parts.fragment == nil,
              parts.port != 0 else { throw Failure.invalid("r") }
        if blockedHost(host) { throw Failure.invalid("r") }
        let decodedPath = parts.path.removingPercentEncoding ?? parts.path
        if decodedPath.split(separator: "/").contains("..") { throw Failure.invalid("r") }
        if parts.path.contains("\\") { throw Failure.invalid("r") }
        if parts.path.hasSuffix("/") { parts.path.removeLast() }
        guard let url = parts.url else { throw Failure.invalid("r") }
        return url
    }

    /// Hosts the app must not contact outside a pairing on the public relay.
    static func blockedHost(_ host: String) -> Bool {
        var lower = host.lowercased()
        if lower.hasPrefix("[") && lower.hasSuffix("]") {
            lower.removeFirst()
            lower.removeLast()
        }
        while lower.hasSuffix(".") { lower.removeLast() }
        if lower == "localhost" || lower.hasSuffix(".localhost") { return true }
        // IPv4 numeric forms.
        let octets = lower.split(separator: ".", omittingEmptySubsequences: false)
        if octets.count == 4, octets.allSatisfy({ !$0.isEmpty && $0.allSatisfy(\.isNumber) }),
           let a = Int(octets[0]), let b = Int(octets[1]),
           (0...255).contains(a), (0...255).contains(b) {
            if a == 127 || a == 0 { return true }
            if a == 169 && b == 254 { return true }
            return false
        }
        if lower.contains(":") {
            if lower == "::1" || lower == "::" { return true }
            if lower == "0:0:0:0:0:0:0:1" || lower == "0:0:0:0:0:0:0:0" { return true }
            if lower.hasPrefix("fe8") || lower.hasPrefix("fe9")
                || lower.hasPrefix("fea") || lower.hasPrefix("feb") { return true }
            if lower.hasPrefix("::ffff:") || lower.hasPrefix("0:0:0:0:0:ffff:") {
                let tail = lower.split(separator: ":").last.map(String.init) ?? ""
                if tail.contains(".") { return true }
                // Mapped hex forms such as ::ffff:7f00:1.
                if let hex = UInt32(tail, radix: 16) {
                    let high = (hex >> 16) & 0xff
                    if high == 127 || high == 0 || (high == 169 && ((hex >> 8) & 0xff) == 254) {
                        return true
                    }
                }
                return true
            }
            return false
        }
        return false
    }
}
