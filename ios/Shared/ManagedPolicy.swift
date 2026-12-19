import CoreFoundation
import Foundation

/// A policy refusal shown to the user. The connect loop stops for it.
enum PolicyError: Error, Equatable, LocalizedError {
    case refused(String)

    var errorDescription: String? {
        switch self {
        case let .refused(message): return message
        }
    }
}

/// Errors that make a managed policy invalid. An invalid policy fails closed.
enum ManagedPolicyError: Error, Equatable {
    case unsupportedVersion(Int)
    case invalid(String)
    case unknownKey(String)
}

/// Managed enterprise policy for the iPhone app (`managed-policy-v1`).
///
/// MDM delivers the managed app configuration dictionary under the
/// `com.apple.configuration.managed` UserDefaults key. Its keys use the same
/// schema as the desktop `policy.toml` (a single `TerminatorManagedPolicy`
/// wrapper value containing that dictionary, JSON string or data is also
/// accepted). Top-level app-writable keys are never read as policy:
///
///     {
///       "version": 1,
///       "relay": {
///         "disabled": false, "require_managed": true,
///         "managed_url": "wss://relay.corp.example",
///         "allow_urls": [], "allow_hosts": [], "deny_urls": [], "deny_hosts": []
///       },
///       "disable_terminal": false,
///       "disable_notice_text": false,
///       "disable_phone_page": false,
///       "dialer": { "mode": "proxy", "proxy": "...", "command": "...", "timeout_seconds": 10 }
///     }
///
/// Unknown keys, bad types or a bad value make the policy fail closed.
struct ManagedPolicy: Equatable {
    struct Relay: Equatable {
        var disabled = false
        var requireManaged = false
        var managedURL: String?
        var allowURLs: [String] = []
        var allowHosts: [String] = []
        var denyURLs: [String] = []
        var denyHosts: [String] = []
    }

    /// UserDefaults key for the MDM-managed app configuration dictionary.
    static let userDefaultsKey = "com.apple.configuration.managed"

    var relay = Relay()
    var disablePhonePage = false
    var disableTerminal = false
    var disableNoticeText = false
    /// Full control expiry in minutes; 0 means no expiry. The computer
    /// policy is authoritative; this app also enforces a local timer when the
    /// key is in its MDM policy.
    var terminalControlMinutes = 0
    /// Present only when a managed value exists and is invalid.
    var failure: String?
    /// True when a managed key exists (valid or invalid).
    var managed = false

    static let unmanaged = ManagedPolicy()

    /// A policy that turns remote features off after an invalid source.
    static func failClosed(_ reason: String) -> ManagedPolicy {
        var policy = ManagedPolicy()
        policy.relay.disabled = true
        policy.disableTerminal = true
        policy.disableNoticeText = true
        policy.disablePhonePage = true
        policy.failure = reason
        policy.managed = true
        return policy
    }

    /// Reads the MDM managed app configuration dictionary. Absent means an
    /// unmanaged install; a non-dictionary or invalid value fails closed.
    static func load(defaults: UserDefaults = .standard) -> ManagedPolicy {
        guard let raw = defaults.object(forKey: userDefaultsKey) else {
            return .unmanaged
        }
        guard let dictionary = raw as? [String: Any] else {
            return failClosed("Managed app configuration is not a dictionary.")
        }
        do {
            if let wrapped = dictionary["TerminatorManagedPolicy"] {
                try checkKeys(dictionary, allowed: ["TerminatorManagedPolicy"], prefix: "managedConfiguration.")
                return try parse(wrapped)
            }
            return try parse(dictionary)
        } catch {
            return failClosed(describe(error))
        }
    }

    static func describe(_ error: Error) -> String {
        switch error {
        case let ManagedPolicyError.unsupportedVersion(version):
            return "Unsupported managed policy version \(version); expected 1."
        case let ManagedPolicyError.invalid(detail):
            return "Managed policy value is invalid: \(detail)."
        case let ManagedPolicyError.unknownKey(key):
            return "Managed policy has an unknown key: \(key)."
        default:
            return "Managed policy is invalid."
        }
    }

    /// Parses a dictionary, JSON string or JSON/plist data with strict keys.
    static func parse(_ value: Any) throws -> ManagedPolicy {
        let dictionary = try dictionary(from: value)
        var policy = ManagedPolicy()
        policy.managed = true
        try checkKeys(dictionary, allowed: [
            "version", "relay", "disable_phone_page", "disable_terminal",
            "disable_notice_text", "dialer", "terminal_control_minutes",
        ], prefix: "")
        if let version = dictionary["version"] {
            let number = try int(version, "version")
            guard number == 1 else { throw ManagedPolicyError.unsupportedVersion(number) }
        }
        policy.disablePhonePage = try bool(dictionary["disable_phone_page"], "disable_phone_page", default: false)
        policy.disableTerminal = try bool(dictionary["disable_terminal"], "disable_terminal", default: false)
        policy.disableNoticeText = try bool(dictionary["disable_notice_text"], "disable_notice_text", default: false)
        if let minutes = dictionary["terminal_control_minutes"] {
            let number = try int(minutes, "terminal_control_minutes")
            guard (0...1440).contains(number) else {
                throw ManagedPolicyError.invalid("terminal_control_minutes")
            }
            policy.terminalControlMinutes = number
        }
        if let relayValue = dictionary["relay"] {
            policy.relay = try parseRelay(relayValue)
        }
        if let dialerValue = dictionary["dialer"] {
            try validateDialer(dialerValue)
        }
        try policy.validate()
        return policy
    }

    private static func parseRelay(_ value: Any) throws -> Relay {
        let dictionary = try dictionary(from: value, name: "relay")
        try checkKeys(dictionary, allowed: [
            "disabled", "require_managed", "managed_url", "allow_urls",
            "allow_hosts", "deny_urls", "deny_hosts",
        ], prefix: "relay.")
        var relay = Relay()
        relay.disabled = try bool(dictionary["disabled"], "relay.disabled", default: false)
        relay.requireManaged = try bool(dictionary["require_managed"], "relay.require_managed", default: false)
        if let raw = dictionary["managed_url"] {
            relay.managedURL = try string(raw, "relay.managed_url")
        }
        relay.allowURLs = try strings(dictionary["allow_urls"], "relay.allow_urls")
        relay.allowHosts = try strings(dictionary["allow_hosts"], "relay.allow_hosts")
        relay.denyURLs = try strings(dictionary["deny_urls"], "relay.deny_urls")
        relay.denyHosts = try strings(dictionary["deny_hosts"], "relay.deny_hosts")
        return relay
    }

    private static func validateDialer(_ value: Any) throws {
        let dictionary = try dictionary(from: value, name: "dialer")
        try checkKeys(dictionary, allowed: ["mode", "proxy", "command", "timeout_seconds"], prefix: "dialer.")
        let mode = try dictionary["mode"].map { try string($0, "dialer.mode") } ?? "os"
        guard ["os", "proxy", "command"].contains(mode) else {
            throw ManagedPolicyError.invalid("dialer.mode")
        }
        if let timeout = dictionary["timeout_seconds"] {
            let number = try int(timeout, "dialer.timeout_seconds")
            guard (0...120).contains(number) else {
                throw ManagedPolicyError.invalid("dialer.timeout_seconds")
            }
        }
        let proxy = try dictionary["proxy"].map { try string($0, "dialer.proxy") } ?? ""
        let command = try dictionary["command"].map { try string($0, "dialer.command") } ?? ""
        if mode == "proxy", !Self.validProxy(proxy) {
            throw ManagedPolicyError.invalid("dialer.proxy")
        }
        if mode == "command", (!command.hasPrefix("/") || hasControlOrInvalidPath(command)) {
            throw ManagedPolicyError.invalid("dialer.command")
        }
    }

    private static func validProxy(_ text: String) -> Bool {
        guard let parts = URLComponents(string: text), parts.scheme?.lowercased() == "http",
              let host = parts.host, !host.isEmpty, parts.port != nil,
              parts.user == nil, parts.password == nil,
              parts.query == nil, parts.fragment == nil,
              parts.path.isEmpty || parts.path == "/"
        else { return false }
        return true
    }

    private func validate() throws {
        if relay.requireManaged && relay.managedURL == nil {
            throw ManagedPolicyError.invalid("relay.require_managed needs relay.managed_url")
        }
        var urls: [String] = []
        if let managedURL = relay.managedURL { urls.append(managedURL) }
        urls.append(contentsOf: relay.allowURLs)
        urls.append(contentsOf: relay.denyURLs)
        for url in urls where Self.normalizeURL(url) == nil {
            throw ManagedPolicyError.invalid("relay URL must be wss://HOST[:PORT][/PATH]")
        }
        for host in relay.allowHosts + relay.denyHosts where Self.canonicalHost(host) == nil {
            throw ManagedPolicyError.invalid("relay host list has a bad host name")
        }
        if let managedURL = relay.managedURL, !relayAllows(managedURL) {
            throw ManagedPolicyError.invalid("relay.managed_url is refused by the relay rules")
        }
    }

    /// True when `url` is an allowed relay URL under this policy. Comparison
    /// is canonical: case, trailing slashes, default ports and trailing host
    /// dots cannot bypass a deny rule or skip an allow rule.
    func relayAllows(_ url: String) -> Bool {
        guard !relay.disabled, let normalized = Self.normalizeURL(url),
              let host = Self.hostKey(normalized) else { return false }
        if let managed = relay.managedURL {
            guard let normalizedManaged = Self.normalizeURL(managed), normalized == normalizedManaged else {
                return false
            }
        }
        if relay.denyURLs.contains(where: { Self.normalizeURL($0) == normalized }) { return false }
        if relay.denyHosts.contains(where: { Self.canonicalHost($0) == host }) { return false }
        if relay.allowURLs.isEmpty && relay.allowHosts.isEmpty { return true }
        if relay.allowURLs.contains(where: { Self.normalizeURL($0) == normalized }) { return true }
        return relay.allowHosts.contains { Self.canonicalHost($0) == host }
    }

    /// Why a relay URL is refused, or nil when it is allowed.
    func relayProblem(_ url: URL) -> String? {
        if let failure { return "Managed policy is invalid: \(failure)" }
        if relayAllows(url.absoluteString) { return nil }
        if relay.disabled { return "The relay is disabled by your organization." }
        if relay.managedURL != nil { return "This computer uses a relay that is not managed by your organization." }
        return "This relay is not allowed by your organization."
    }

    /// Terminal and chat access is served only when policy allows it.
    var allowsTerminal: Bool { !disableTerminal && failure == nil && !relay.disabled }

    /// Notice text is shown only when policy allows it.
    var allowsNoticeText: Bool { !disableNoticeText && failure == nil }

    /// True when a locally observed Full control grant passed the policy
    /// limit. The computer also enforces its own policy when configured.
    func localControlExpired(startedAt: Date, now: Date) -> Bool {
        guard allowsTerminal, terminalControlMinutes > 0 else { return false }
        return now.timeIntervalSince(startedAt) >= TimeInterval(terminalControlMinutes * 60)
    }

    // MARK: Parsing helpers

    fileprivate static func dictionary(from value: Any, name: String? = nil) throws -> [String: Any] {
        if let dictionary = value as? [String: Any] {
            return dictionary
        }
        if let text = value as? String, let data = text.data(using: .utf8) {
            return try dictionary(fromData: data, name: name)
        }
        if let data = value as? Data {
            return try dictionary(fromData: data, name: name)
        }
        throw ManagedPolicyError.invalid(name ?? "policy")
    }

    fileprivate static func dictionary(fromData data: Data, name: String?) throws -> [String: Any] {
        if let object = try? JSONSerialization.jsonObject(with: data),
           let dictionary = object as? [String: Any] {
            return dictionary
        }
        if let object = try? PropertyListSerialization.propertyList(from: data, format: nil),
           let dictionary = object as? [String: Any] {
            return dictionary
        }
        throw ManagedPolicyError.invalid(name ?? "policy")
    }

    fileprivate static func checkKeys(_ dictionary: [String: Any], allowed: Set<String>, prefix: String) throws {
        for key in dictionary.keys where !allowed.contains(key) {
            throw ManagedPolicyError.unknownKey(prefix + key)
        }
    }

    fileprivate static func bool(_ value: Any?, _ name: String, default fallback: Bool) throws -> Bool {
        guard let value else { return fallback }
        guard let number = value as? NSNumber, CFGetTypeID(number) == CFBooleanGetTypeID() else {
            throw ManagedPolicyError.invalid(name)
        }
        return number.boolValue
    }

    /// Accepts only integer numbers: booleans, floats and out-of-range values fail.
    fileprivate static func int(_ value: Any, _ name: String) throws -> Int {
        guard let number = value as? NSNumber,
              CFGetTypeID(number) != CFBooleanGetTypeID(),
              !CFNumberIsFloatType(number)
        else { throw ManagedPolicyError.invalid(name) }
        let raw = number.int64Value
        guard number.compare(NSNumber(value: raw)) == .orderedSame,
              let result = Int(exactly: raw)
        else { throw ManagedPolicyError.invalid(name) }
        return result
    }

    private static func string(_ value: Any, _ name: String) throws -> String {
        guard let text = value as? String, !text.containsControl else {
            throw ManagedPolicyError.invalid(name)
        }
        return text
    }

    private static func hasControlOrInvalidPath(_ text: String) -> Bool {
        text.isEmpty || text.containsControl
    }

    private static func strings(_ value: Any?, _ name: String) throws -> [String] {
        guard let value else { return [] }
        guard let list = value as? [Any] else { throw ManagedPolicyError.invalid(name) }
        return try list.map { try string($0, name) }
    }

    private static func canonicalHost(_ host: String) -> String? {
        let trimmed = String(host.reversed().drop(while: { $0 == "." }).reversed())
        guard !trimmed.isEmpty else { return nil }
        let lowered = trimmed.lowercased()
        guard lowered.utf8.count <= 253 else { return nil }
        let labels = lowered.split(separator: ".", omittingEmptySubsequences: false)
        for label in labels {
            guard !label.isEmpty, label.utf8.count <= 63,
                  !label.hasPrefix("-"), !label.hasSuffix("-"),
                  label.utf8.allSatisfy({ byte in
                      (byte >= 48 && byte <= 57) || (byte >= 65 && byte <= 90)
                          || (byte >= 97 && byte <= 122) || byte == 45
                  })
            else { return nil }
        }
        return lowered
    }

    /// Normalizes `wss://HOST[:PORT][/PATH]`; nil for anything else.
    static func normalizeURL(_ text: String) -> String? {
        guard !text.containsControlOrWhitespace,
              let parts = URLComponents(string: text), let rawHost = parts.host,
              parts.scheme?.lowercased() == "wss", parts.user == nil, parts.password == nil,
              parts.query == nil, parts.fragment == nil,
              let host = canonicalHost(rawHost)
        else { return nil }
        let port = parts.port ?? 443
        guard (1...65535).contains(port), !parts.path.containsControlOrWhitespace else { return nil }
        var path = parts.path
        while path.hasSuffix("/") { path.removeLast() }
        if !path.isEmpty && !path.hasPrefix("/") { return nil }
        return "wss://\(host):\(port)\(path)"
    }

    private static func hostKey(_ normalized: String) -> String? {
        URLComponents(string: normalized)?.host.flatMap(canonicalHost)
    }
}

private extension String {
    var containsControl: Bool {
        unicodeScalars.contains { CharacterSet.controlCharacters.contains($0) }
    }

    var containsControlOrWhitespace: Bool {
        unicodeScalars.contains {
            CharacterSet.controlCharacters.contains($0) || CharacterSet.whitespaces.contains($0)
        }
    }
}

/// The shared keychain snapshot of the app's managed policy. The notification
/// extension runs in its own process, so the app publishes both the managed
/// policy and an explicit unmanaged marker here for the extension to enforce.
///
/// The snapshot carries a publish time. An extension that can read the
/// current MDM policy directly enforces it at once and ignores snapshot age
/// when both agree. When the extension cannot see the MDM policy, EVERY
/// snapshot (managed or explicit unmanaged) is trusted only for
/// `ManagedPolicyStore.snapshotMaxAge` (5 minutes), so a policy change while
/// the app is closed fails closed quickly. The app refreshes the snapshot
/// while foreground so notice text in pushes stays available.
struct ManagedPolicySnapshot: Equatable {
    var managed: Bool
    var disableNoticeText: Bool
    var disableTerminal: Bool
    var terminalControlMinutes: Int
    /// Unix seconds when the app published this snapshot.
    var publishedAt: Int64

    var allowsNoticeText: Bool { !disableNoticeText }

    static func from(_ policy: ManagedPolicy, publishedAt: Date = Date()) -> Self {
        Self(
            managed: policy.managed,
            disableNoticeText: policy.disableNoticeText,
            disableTerminal: policy.disableTerminal,
            terminalControlMinutes: policy.terminalControlMinutes,
            publishedAt: Int64(publishedAt.timeIntervalSince1970)
        )
    }

    func encode() -> Data? {
        let dictionary: [String: Any] = [
            "version": 1,
            "managed": managed,
            "disable_notice_text": disableNoticeText,
            "disable_terminal": disableTerminal,
            "terminal_control_minutes": terminalControlMinutes,
            "published_at": publishedAt,
        ]
        return try? JSONSerialization.data(withJSONObject: dictionary)
    }

    static func parse(_ data: Data) throws -> Self {
        let dictionary = try ManagedPolicy.dictionary(fromData: data, name: "policy snapshot")
        try ManagedPolicy.checkKeys(dictionary, allowed: [
            "version", "managed", "disable_notice_text", "disable_terminal",
            "terminal_control_minutes", "published_at",
        ], prefix: "snapshot.")
        if let version = dictionary["version"] {
            let number = try ManagedPolicy.int(version, "snapshot.version")
            guard number == 1 else { throw ManagedPolicyError.unsupportedVersion(number) }
        }
        guard let managedValue = dictionary["managed"] else {
            throw ManagedPolicyError.invalid("snapshot.managed")
        }
        let managed = try ManagedPolicy.bool(managedValue, "snapshot.managed", default: false)
        let disableNoticeText = try ManagedPolicy.bool(
            dictionary["disable_notice_text"], "snapshot.disable_notice_text", default: false
        )
        let disableTerminal = try ManagedPolicy.bool(
            dictionary["disable_terminal"], "snapshot.disable_terminal", default: false
        )
        let minutes: Int
        if let value = dictionary["terminal_control_minutes"] {
            minutes = try ManagedPolicy.int(value, "snapshot.terminal_control_minutes")
        } else {
            minutes = 0
        }
        guard (0...1440).contains(minutes) else {
            throw ManagedPolicyError.invalid("snapshot.terminal_control_minutes")
        }
        guard let published = dictionary["published_at"] else {
            throw ManagedPolicyError.invalid("snapshot.published_at")
        }
        let publishedAt = try ManagedPolicy.int(published, "snapshot.published_at")
        guard publishedAt > 0 else {
            throw ManagedPolicyError.invalid("snapshot.published_at")
        }
        return Self(
            managed: managed,
            disableNoticeText: disableNoticeText,
            disableTerminal: disableTerminal,
            terminalControlMinutes: minutes,
            publishedAt: Int64(publishedAt)
        )
    }
}

struct ManagedPolicyStore {
    static let account = "policy.managed"
    /// How long the extension trusts any snapshot when it cannot see the
    /// current MDM policy itself. Older snapshots fail closed.
    static let snapshotMaxAge: TimeInterval = 5 * 60
    /// Accept small clock skew into the future.
    static let snapshotFutureSkew: TimeInterval = 60

    private let keychain: SecretStore

    init(bundle: Bundle = .main) {
        let group = bundle.object(forInfoDictionaryKey: PushSecretsStore.groupInfoKey) as? String
        keychain = KeychainStore(service: "terminator-remote.policy", accessGroup: group)
    }

    init(store: SecretStore) {
        keychain = store
    }

    /// Publishes the current app policy or an explicit unmanaged marker.
    /// On write failure the old snapshot is deleted; if deletion cannot be
    /// confirmed, a fail-closed snapshot is written. Returns false when the
    /// requested snapshot could not be stored.
    @discardableResult
    func publish(_ policy: ManagedPolicy, now: Date = Date()) -> Bool {
        let snapshot = ManagedPolicySnapshot.from(policy, publishedAt: now)
        guard let data = snapshot.encode() else {
            _ = keychain.delete(Self.account)
            return false
        }
        do {
            try keychain.write(data, account: Self.account)
            return true
        } catch {
            if keychain.delete(Self.account) {
                return false
            }
            let closed = ManagedPolicySnapshot.from(
                ManagedPolicy.failClosed("Shared policy could not be published."),
                publishedAt: now
            )
            if let closedData = closed.encode() {
                try? keychain.write(closedData, account: Self.account)
            }
            return false
        }
    }

    /// Reads the shared snapshot; missing or damaged snapshots return nil.
    func readSnapshot() -> ManagedPolicySnapshot? {
        guard let data = keychain.read(Self.account) else { return nil }
        return try? ManagedPolicySnapshot.parse(data)
    }

    /// True when the snapshot's publish time is within the freshness window
    /// (small future clock skew accepted).
    static func snapshotIsFresh(_ snapshot: ManagedPolicySnapshot, now: Date = Date()) -> Bool {
        let age = now.timeIntervalSince1970 - Double(snapshot.publishedAt)
        return age >= -snapshotFutureSkew && age <= snapshotMaxAge
    }

    /// The extension check. The extension's own MDM policy (when visible)
    /// decides immediately and must agree with the shared snapshot. When the
    /// extension cannot see MDM policy, ANY snapshot (managed or explicit
    /// unmanaged) is accepted only while fresh (`snapshotMaxAge`) and must
    /// allow notice text. Missing, damaged, mismatched, stale or refused
    /// snapshots fail closed.
    static func noticeTextAllowed(
        defaults: UserDefaults = .standard,
        store: ManagedPolicyStore,
        now: Date = Date()
    ) -> Bool {
        let direct = ManagedPolicy.load(defaults: defaults)
        if direct.managed {
            guard direct.allowsNoticeText else { return false }
            guard let shared = store.readSnapshot(),
                  shared.managed,
                  shared.disableNoticeText == direct.disableNoticeText
            else { return false }
            return true
        }
        guard let shared = store.readSnapshot(),
              snapshotIsFresh(shared, now: now)
        else { return false }
        return !shared.managed || shared.allowsNoticeText
    }
}
