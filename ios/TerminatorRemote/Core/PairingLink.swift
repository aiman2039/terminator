import CryptoKit
import Darwin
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

    /// The pinned key fingerprint as shown to people: the first 16 bytes in
    /// hex pairs. Pairing and Settings use this one format.
    static func fingerprintText(_ fingerprint: Data) -> String {
        fingerprint.prefix(16).map { String(format: "%02X", $0) }.joined(separator: ":")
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

    /// Hosts the app must not contact outside a pairing on the public
    /// relay. Canonical WHATWG IPv4 forms (shorthand, hex, octal) and
    /// canonical IPv6 forms are checked the same way as the Rust core.
    static func blockedHost(_ host: String) -> Bool {
        var lower = host.lowercased()
        if lower.hasPrefix("[") && lower.hasSuffix("]") {
            lower.removeFirst()
            lower.removeLast()
        }
        while lower.hasSuffix(".") { lower.removeLast() }
        if lower == "localhost" || lower.hasSuffix(".localhost") { return true }
        if lower.contains(":") {
            guard let ipv6 = ipv6Bytes(lower) else { return true }
            return !publicIPv6(ipv6)
        }
        if let ipv4 = ipv4Value(lower) {
            return !publicIPv4(ipv4)
        }
        // A host whose last label looks numeric is parsed as IPv4 by
        // WHATWG and refused when malformed.
        let last = lower.split(separator: ".", omittingEmptySubsequences: false).last ?? ""
        if let first = last.unicodeScalars.first, first.value >= 48 && first.value <= 57 {
            return true
        }
        return false
    }

    /// WHATWG IPv4 parser: one to four numeric parts in decimal, octal
    /// (leading 0) or hex (0x). Returns the canonical 32-bit value.
    private static func ipv4Value(_ host: String) -> UInt32? {
        let parts = host.split(separator: ".", omittingEmptySubsequences: false)
        guard !parts.isEmpty, parts.count <= 4 else { return nil }
        var numbers: [UInt64] = []
        for part in parts {
            guard let value = ipv4Number(part) else { return nil }
            numbers.append(value)
        }
        for value in numbers.dropLast() where value > 255 { return nil }
        let last = numbers[numbers.count - 1]
        let maxLast: UInt64 = 1 << (8 * (5 - numbers.count))
        guard last < maxLast else { return nil }
        var value = last
        for (index, number) in numbers.dropLast().enumerated() {
            value += number << (8 * (3 - index))
        }
        return UInt32(truncatingIfNeeded: value)
    }

    private static func ipv4Number(_ part: Substring) -> UInt64? {
        guard !part.isEmpty else { return nil }
        var digits = part
        var radix: UInt64 = 10
        if digits.count >= 2 && (digits.hasPrefix("0x") || digits.hasPrefix("0X")) {
            radix = 16
            digits = digits.dropFirst(2)
        } else if digits.count >= 2 && digits.hasPrefix("0") {
            radix = 8
            digits = digits.dropFirst(1)
        }
        if digits.isEmpty { return 0 }
        var value: UInt64 = 0
        for scalar in digits.unicodeScalars {
            let v = scalar.value
            let digit: UInt64
            switch v {
            case 48...57: digit = UInt64(v - 48)
            case 65...70: digit = UInt64(v - 55)
            case 97...102: digit = UInt64(v - 87)
            default: return nil
            }
            if digit >= radix { return nil }
            let (shifted, overflow1) = value.multipliedReportingOverflow(by: radix)
            let (next, overflow2) = shifted.addingReportingOverflow(digit)
            if overflow1 || overflow2 || next > 0xffff_ffff { return nil }
            value = next
        }
        return value
    }

    private static func publicIPv4(_ value: UInt32) -> Bool {
        let a = (value >> 24) & 0xff
        let b = (value >> 16) & 0xff
        let c = (value >> 8) & 0xff
        if a == 0 || a == 10 || a == 127 || a >= 224 { return false }
        if a == 100 && (b >= 64 && b <= 127) { return false }
        if a == 169 && b == 254 { return false }
        if a == 172 && (b >= 16 && b <= 31) { return false }
        if a == 192 && b == 168 { return false }
        if a == 192 && b == 0 && (c == 0 || c == 2) { return false }
        if a == 198 && (b == 18 || b == 19 || (b == 51 && c == 100)) { return false }
        if a == 203 && b == 0 && c == 113 { return false }
        return true
    }

    private static func ipv6Bytes(_ host: String) -> [UInt8]? {
        var address = in6_addr()
        guard host.withCString({ inet_pton(AF_INET6, $0, &address) }) == 1 else { return nil }
        return withUnsafeBytes(of: &address) { Array($0) }
    }

    private static func publicIPv6(_ bytes: [UInt8]) -> Bool {
        guard bytes.count == 16 else { return false }
        let first = bytes[0]
        if (first & 0xe0) != 0x20 { return false }
        if first == 0xfc || first == 0xfd { return false }
        if first == 0xfe && (bytes[1] & 0xc0) == 0x80 { return false }
        if first == 0xfe && (bytes[1] & 0xc0) == 0xc0 { return false }
        if first == 0xff { return false }
        // IPv4-mapped and IPv4-compatible forms.
        if bytes[0..<10].allSatisfy({ $0 == 0 }) {
            if bytes[10] == 0xff && bytes[11] == 0xff { return false }
            if bytes[10] == 0 && bytes[11] == 0 { return false }
        }
        if first == 0x20 && bytes[1] == 0x01 && bytes[2] == 0x0d && bytes[3] == 0xb8 {
            return false
        }
        return true
    }
}
