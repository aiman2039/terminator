import Foundation
#if canImport(Darwin)
import Darwin
#endif

/// Where a link goes inside the app.
enum AppTab: String, Equatable, Hashable {
    case sessions
    case changes
    case files
}

/// One parsed `terminator://` deep link.
struct AppRoute: Equatable, Hashable {
    enum Destination: Equatable, Hashable {
        case pair(PairingLink)
        case session(String)
        case notice(String)
        case project(id: String, tab: AppTab?, path: String?, line: Int?)
        case file(project: String?, path: String, line: Int?, column: Int?)
    }

    let room: String?
    let destination: Destination
}

/// A file path, optionally with a line and column, for native review.
struct FileReference: Equatable, Hashable {
    let project: String?
    let room: String?
    let path: String
    let line: Int?
    let column: Int?

    var pathLine: String {
        var text = path
        if let line {
            text += ":\(line)"
            if let column { text += ":\(column)" }
        }
        return text
    }
}

/// Settings that change how links open on the phone.
struct LinkPreferences: Equatable {
    var trustedSchemes: Set<String> = []

    private static let key = "trustedLinkSchemes"
    /// Only known safe app-link schemes can skip the per-open question.
    /// Unknown, legacy and system schemes (tel, sms, shortcuts, workflow,
    /// itms-services, settings, …) always ask on every open.
    static let autoTrustableSchemes: Set<String> = [
        "mailto", "ssh", "sftp", "ftp",
        "vscode", "vscode-insiders", "cursor", "zed", "warp", "iterm2",
        "mastodon", "slack", "obsidian", "notion", "things", "bear", "drafts",
    ]

    static func canTrust(_ scheme: String) -> Bool {
        autoTrustableSchemes.contains(scheme.lowercased())
    }

    /// Kept for UI/tests: any scheme outside the safe allowlist never gets
    /// a one-tap "Always Allow".
    static func isDangerous(_ scheme: String) -> Bool {
        !canTrust(scheme)
    }

    static func load(from defaults: UserDefaults = .standard) -> LinkPreferences {
        let list = defaults.stringArray(forKey: key) ?? []
        let trusted = Set(list.map { $0.lowercased() }.filter { canTrust($0) })
        return LinkPreferences(trustedSchemes: trusted)
    }

    func save(to defaults: UserDefaults = .standard) {
        defaults.set(trustedSchemes.sorted(), forKey: Self.key)
    }

    mutating func trust(_ scheme: String) {
        let lower = scheme.lowercased()
        guard Self.canTrust(lower) else { return }
        trustedSchemes.insert(lower)
    }

    mutating func remove(_ scheme: String) {
        trustedSchemes.remove(scheme.lowercased())
    }

    func isTrusted(_ scheme: String) -> Bool {
        let lower = scheme.lowercased()
        return Self.canTrust(lower) && trustedSchemes.contains(lower)
    }
}

/// What the app does with one URL or file reference.
enum LinkDecision: Equatable {
    /// Shell-integration mark links are never opened.
    case ignore
    /// Open with the system browser (Universal Links open installed apps).
    case browser(URL)
    /// A loopback address: never Safari on the phone.
    case local(URL)
    /// A `terminator://` route or a native review file.
    case route(AppRoute)
    case file(FileReference)
    /// An untrusted scheme: ask first, with Copy and Trust actions.
    case askCustom(URL, scheme: String)
    /// A trusted custom scheme: open directly.
    case custom(URL)
    /// A terminal OSC 8 link whose visible text differs from its target:
    /// show the real target and ask before leaving the app.
    case confirmHidden(URL, shown: String)
    case invalid(String)
}

/// Parses and classifies every link the app shows.
struct LinkRouter {
    var preferences = LinkPreferences()

    static let maxText = 4096

    /// A URL from chat, a notice or the terminal.
    func route(_ url: URL) -> LinkDecision {
        let raw = url.absoluteString
        let lower = raw.lowercased()
        if lower.hasPrefix("terminator-mark:") { return .ignore }
        guard let scheme = url.scheme?.lowercased(), !scheme.isEmpty else {
            return .invalid("This link has no scheme.")
        }
        switch scheme {
        case "http", "https":
            return Self.isLoopback(url) ? .local(url) : .browser(url)
        case "file":
            let path = url.path
            guard let clean = Self.cleanPath(path), !clean.isEmpty else {
                return .invalid("This file link has no path.")
            }
            return .file(FileReference(project: nil, room: nil, path: clean, line: nil, column: nil))
        case "terminator":
            guard let route = Self.parseTerminator(raw) else {
                return .invalid("This Terminator link is not valid.")
            }
            return .route(route)
        default:
            if preferences.isTrusted(scheme) { return .custom(url) }
            return .askCustom(url, scheme: scheme)
        }
    }

    /// A terminal link. `shown` is the visible cell text of an explicit
    /// (OSC 8) link, nil for a link detected in the visible text itself.
    /// When the target is not what the cells show, a link that would leave
    /// the app asks first and shows the real target.
    func routeTerminalLink(_ target: String, shown: String?, project: String? = nil, room: String? = nil) -> LinkDecision? {
        guard let decision = routeText(target, project: project, room: room) else { return nil }
        guard let shown, !Self.terminalText(shown, matches: target) else { return decision }
        switch decision {
        case let .browser(url), let .custom(url):
            return .confirmHidden(url, shown: shown.trimmingCharacters(in: .whitespacesAndNewlines.union(.controlCharacters)))
        default:
            // Loopback and untrusted schemes already ask and show the target;
            // in-app routes never leave the app or send text.
            return decision
        }
    }

    /// True when the visible text names the same link as the target: equal
    /// after trimming, ignoring case in the scheme and host, a trailing `/`,
    /// and a missing `http(s)://` in the visible text.
    static func terminalText(_ shown: String, matches target: String) -> Bool {
        let trim = CharacterSet.whitespacesAndNewlines.union(.controlCharacters)
        let visible = normalizedLink(shown.trimmingCharacters(in: trim))
        let real = normalizedLink(target.trimmingCharacters(in: trim))
        guard !visible.isEmpty else { return false }
        if visible == real { return true }
        for scheme in ["https://", "http://"] where real.hasPrefix(scheme) && !visible.contains("://") {
            if visible == String(real.dropFirst(scheme.count)) { return true }
        }
        return false
    }

    /// True when an OSC 8 cell payload (`params;URL`) is the link that
    /// SwiftTerm reports for a tap. Its tap handler splits at every `;` and
    /// reports the second field, so a URL with a `;` arrives cut; its link
    /// lookup reports the whole URL. Both forms match.
    static func payload(_ payload: String, reports target: String) -> Bool {
        let fields = payload.split(separator: ";", omittingEmptySubsequences: false)
        guard fields.count > 1 else { return false }
        return fields[1] == target || fields.dropFirst().joined(separator: ";") == target
    }

    /// The visible text to compare for a tapped link that no OSC 8 cell on
    /// the screen explains: nil (the text is the target) only when the target
    /// itself is visible in `screen`, else "" so the app asks first. Rows are
    /// joined without a separator, so a wrapped link is found.
    static func unexplainedText(target: String, screen: [String]) -> String? {
        !target.isEmpty && screen.joined().contains(target) ? nil : ""
    }

    /// Lowercases `scheme://authority` and drops one trailing `/`.
    private static func normalizedLink(_ text: String) -> String {
        var out = text
        if let sep = out.range(of: "://") {
            let authorityEnd = out[sep.upperBound...].firstIndex(where: { "/?#".contains($0) }) ?? out.endIndex
            out = out[..<authorityEnd].lowercased() + out[authorityEnd...]
        }
        if out.hasSuffix("/") { out.removeLast() }
        return out
    }

    /// A text value from a notice, selection or chat: a URL or `path:line`.
    func routeText(_ text: String, project: String? = nil, room: String? = nil) -> LinkDecision? {
        let trimmed = Self.trimMarkup(text)
        guard !trimmed.isEmpty else { return nil }
        if trimmed.lowercased().hasPrefix("terminator-mark:") { return .ignore }
        if let file = Self.parsePathLine(trimmed, project: project, room: room) {
            return .file(file)
        }
        if let url = URL(string: trimmed), let scheme = url.scheme, !scheme.isEmpty,
           !trimmed.contains(where: \.isWhitespace) {
            return route(url)
        }
        return nil
    }

    /// True for localhost (including trailing dot and `*.localhost`),
    /// loopback and unspecified IPv4 forms (`127.1`, hex/decimal shorthand,
    /// `0.0.0.0`) and IPv6 loopback / IPv4-mapped loopback forms.
    static func isLoopback(_ url: URL) -> Bool {
        guard let raw = url.host?.lowercased() else { return false }
        var host = raw.trimmingCharacters(in: CharacterSet(charactersIn: "[]"))
        while host.hasSuffix(".") { host.removeLast() }
        if host == "localhost" || host.hasSuffix(".localhost") { return true }
        if let value = ipv4Value(host), value == 0 || (value >> 24) == 127 { return true }
        return isLoopbackIPv6(host)
    }

    static func ipv4Value(_ host: String) -> UInt32? {
        let parts = host.split(separator: ".", omittingEmptySubsequences: false)
        guard (1...4).contains(parts.count) else { return nil }
        var values: [UInt64] = []
        for part in parts {
            guard !part.isEmpty else { return nil }
            let (radix, digits): (Int, Substring)
            if part.hasPrefix("0x") {
                radix = 16
                digits = part.dropFirst(2)
            } else if part.count > 1 && part.hasPrefix("0") {
                radix = 8
                digits = part.dropFirst()
            } else {
                radix = 10
                digits = part
            }
            guard !digits.isEmpty, let value = UInt64(digits, radix: radix) else { return nil }
            values.append(value)
        }
        switch values.count {
        case 1:
            guard values[0] <= UInt64(UInt32.max) else { return nil }
            return UInt32(values[0])
        case 2:
            guard values[0] <= 0xff, values[1] <= 0xffffff else { return nil }
            return UInt32(values[0]) << 24 | UInt32(values[1])
        case 3:
            guard values[0] <= 0xff, values[1] <= 0xff, values[2] <= 0xffff else { return nil }
            return UInt32(values[0]) << 24 | UInt32(values[1]) << 16 | UInt32(values[2])
        default:
            guard values.allSatisfy({ $0 <= 0xff }) else { return nil }
            return UInt32(values[0]) << 24 | UInt32(values[1]) << 16
                | UInt32(values[2]) << 8 | UInt32(values[3])
        }
    }

    static func isLoopbackIPv6(_ host: String) -> Bool {
        #if canImport(Darwin)
        var text = host
        if let zone = text.firstIndex(of: "%") { text = String(text[..<zone]) }
        var address = in6_addr()
        guard inet_pton(AF_INET6, text, &address) == 1 else { return false }
        let bytes = withUnsafeBytes(of: &address) { Array($0) }
        guard bytes.count == 16 else { return false }
        // :: and ::1.
        if bytes.prefix(15).allSatisfy({ $0 == 0 }) && (bytes[15] == 0 || bytes[15] == 1) {
            return true
        }
        // ::ffff:a.b.c.d (IPv4-mapped) where a.b.c.d is 127.x or 0.0.0.0.
        if bytes.prefix(10).allSatisfy({ $0 == 0 }) && bytes[10] == 0xff && bytes[11] == 0xff {
            let mapped = bytes[12]
            return mapped == 127 || (mapped == 0 && bytes[13] == 0 && bytes[14] == 0 && bytes[15] == 0)
        }
        return false
        #else
        return host == "::1" || host == "::"
        #endif
    }

    /// `terminator://pair|session|notice|project|file?...`
    static func parseTerminator(_ text: String) -> AppRoute? {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let components = URLComponents(string: trimmed),
              components.scheme?.lowercased() == "terminator",
              let host = components.host?.lowercased()
        else { return nil }
        let items = components.queryItems ?? []
        func value(_ name: String) -> String? {
            guard let found = items.first(where: { $0.name == name })?.value else { return nil }
            let trimmed = found.trimmingCharacters(in: .whitespacesAndNewlines)
            return trimmed.isEmpty ? nil : trimmed
        }
        var room: String?
        if let raw = value("room") {
            guard let checked = validRoom(raw) else { return nil }
            room = checked
        }
        switch host {
        case "pair":
            guard let link = try? PairingLink(parsing: trimmed) else { return nil }
            return AppRoute(room: link.roomId, destination: .pair(link))
        case "session":
            guard let session = value("session"), validID(session) else { return nil }
            return AppRoute(room: room, destination: .session(session))
        case "notice":
            guard let id = value("id"), validID(id) else { return nil }
            return AppRoute(room: room, destination: .notice(id))
        case "project":
            guard let id = value("id"), validID(id) else { return nil }
            var tab: AppTab?
            if let raw = value("tab") {
                guard let parsed = AppTab(rawValue: raw.lowercased()) else { return nil }
                tab = parsed
            }
            var path: String?
            if let raw = value("path") {
                guard let clean = cleanPath(raw) else { return nil }
                path = clean
            }
            let line = value("line").flatMap(parsePositive)
            if value("line") != nil, line == nil { return nil }
            return AppRoute(
                room: room,
                destination: .project(id: id, tab: tab, path: path, line: line)
            )
        case "file":
            guard let raw = value("path"), let clean = cleanPath(raw) else { return nil }
            let project = value("project").flatMap { validID($0) ? $0 : nil }
            if value("project") != nil, project == nil { return nil }
            let line = value("line").flatMap(parsePositive)
            let column = value("column").flatMap(parsePositive)
            if (value("line") != nil && line == nil) || (value("column") != nil && column == nil) {
                return nil
            }
            return AppRoute(
                room: room,
                destination: .file(project: project, path: clean, line: line, column: column)
            )
        default:
            return nil
        }
    }

    /// `src/server.ts:42`, `src/server.ts:42:7` or an absolute `file:///` path.
    static func parsePathLine(_ text: String, project: String?, room: String?) -> FileReference? {
        let trimmed = trimMarkup(text)
        guard !trimmed.isEmpty, trimmed.utf8.count <= maxText else { return nil }
        if trimmed.contains("://") || trimmed.hasPrefix("terminator-mark:") { return nil }
        let parts = trimmed.split(separator: ":", omittingEmptySubsequences: false).map(String.init)
        guard parts.count >= 2, var index = parts.indices.last else { return nil }
        var line: Int?
        var column: Int?
        if let last = parsePositive(parts[index]), last > 0 {
            line = last
            index -= 1
            if index >= 1, let possibleLine = parsePositive(parts[index]), possibleLine > 0 {
                // `path:line:column` when there are still path characters before.
                let before = parts[..<index].joined(separator: ":")
                if !before.isEmpty, before.contains(".") || before.contains("/") {
                    column = last
                    line = possibleLine
                    index -= 1
                } else {
                    line = last
                }
            }
        }
        guard let line else { return nil }
        let path = parts[..<(index + 1)].joined(separator: ":")
        guard !path.contains(where: \.isWhitespace), let clean = cleanPath(path) else { return nil }
        let hasShape = clean.contains("/") || clean.contains(".")
        guard hasShape, !clean.hasPrefix("/") || clean.count > 1 else { return nil }
        return FileReference(project: project, room: room, path: clean, line: line, column: column)
    }

    // MARK: Helpers

    static func trimMarkup(_ text: String) -> String {
        var value = text.trimmingCharacters(in: .whitespacesAndNewlines)
        let pairs: [(Character, Character)] = [("`", "`"), ("\"", "\""), ("'", "'")]
        for (open, close) in pairs where value.count >= 2 && value.first == open && value.last == close {
            value = String(value.dropFirst().dropLast())
        }
        while let last = value.last, [".", ",", ";", ")", "]", "}"].contains(last) {
            // Keep a closing bracket that belongs to a path only when no
            // matching opener exists; links rarely end with these.
            value.removeLast()
        }
        return value.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    static func cleanPath(_ raw: String) -> String? {
        var path = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        while path.hasPrefix("./") { path.removeFirst(2) }
        guard !path.isEmpty, path.utf8.count <= maxText,
              !path.contains("\\"), !path.contains("\0"),
              !path.unicodeScalars.contains(where: { CharacterSet.controlCharacters.contains($0) })
        else { return nil }
        if path.split(separator: "/", omittingEmptySubsequences: true).contains("..") {
            return nil
        }
        return path
    }

    static func parsePositive(_ text: String) -> Int? {
        guard !text.isEmpty, text.allSatisfy({ $0.isASCII && $0.isNumber }),
              let value = Int(text), value > 0, value <= 10_000_000
        else { return nil }
        return value
    }

    static func validID(_ value: String) -> Bool {
        !value.isEmpty && value.utf8.count <= 128
            && !value.unicodeScalars.contains(where: { CharacterSet.controlCharacters.contains($0) })
    }

    static func validRoom(_ value: String) -> String? {
        guard value.utf8.count <= 64, !value.isEmpty,
              value.allSatisfy({ $0.isASCII && ($0.isLetter || $0.isNumber || $0 == "-" || $0 == "_") })
        else { return nil }
        return value
    }
}
