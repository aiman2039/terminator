import Foundation
import Testing
@testable import TerminatorRemote

private final class PolicyMemoryStore: SecretStore {
    var items: [String: Data] = [:]

    func read(_ account: String) -> Data? { items[account] }
    func write(_ data: Data, account: String) throws { items[account] = data }
    func delete(_ account: String) { items[account] = nil }
}

struct ManagedPolicyTests {
    private func dict(_ text: String) throws -> [String: Any] {
        let object = try JSONSerialization.jsonObject(with: Data(text.utf8))
        return try #require(object as? [String: Any])
    }

    @Test func unmanagedInstallHasNoPolicy() {
        let policy = ManagedPolicy.load(defaults: UserDefaults(suiteName: "unmanaged-\(UUID().uuidString)")!)
        #expect(!policy.managed)
        #expect(policy.relayProblem(URL(string: "wss://relay.example.com")!) == nil)
        #expect(policy.allowsTerminal)
        #expect(policy.allowsNoticeText)
    }

    @Test func managedRelayIsPinnedAndAllowListWorks() throws {
        let policy = try ManagedPolicy.parse(dict("""
        {
          "version": 1,
          "relay": {
            "require_managed": true,
            "managed_url": "wss://relay.corp.example",
            "deny_hosts": ["blocked.corp.example"]
          }
        }
        """))
        #expect(policy.managed)
        #expect(policy.relayProblem(URL(string: "wss://relay.corp.example")!) == nil)
        #expect(policy.relayProblem(URL(string: "wss://other.example.com")!) != nil)
        // The managed URL is one exact canonical URL. A base path needs allow_hosts.
        #expect(!policy.relayAllows("wss://relay.corp.example/base"))
        #expect(!policy.relayAllows("wss://relay.corp.example.evil.test"))
    }

    @Test func unknownKeysBadValuesAndBadUrlsFailClosed() {
        for bad in [
            #"{"version":1,"unknown":true}"#,
            #"{"version":1,"relay":{"bogus":1}}"#,
            #"{"version":2}"#,
            #"{"version":1,"relay":{"require_managed":true}}"#,
            #"{"version":1,"relay":{"managed_url":"http://relay.corp.example"}}"#,
            #"{"version":1,"relay":{"managed_url":"wss://relay.corp.example","deny_hosts":["relay.corp.example"]}}"#,
            #"{"version":1,"disable_terminal":"yes"}"#,
            #"not json"#,
        ] {
            #expect(throws: (any Error).self) { try ManagedPolicy.parse(dict(bad)) }
            let defaults = UserDefaults(suiteName: "bad-\(UUID().uuidString)")!
            defaults.set(bad, forKey: ManagedPolicy.userDefaultsKey)
            let policy = ManagedPolicy.load(defaults: defaults)
            #expect(policy.managed && policy.failure != nil)
            #expect(policy.relay.disabled)
            #expect(policy.disableTerminal)
            #expect(policy.disableNoticeText)
            #expect(policy.relayProblem(URL(string: "wss://relay.example.com")!) != nil)
            #expect(!policy.allowsTerminal)
        }
    }

    @Test func policySwitchesDisableRemoteFeatures() throws {
        let policy = try ManagedPolicy.parse(dict("""
        {
          "version": 1,
          "disable_terminal": true,
          "disable_notice_text": true,
          "relay": { "disabled": true }
        }
        """))
        #expect(!policy.allowsTerminal)
        #expect(!policy.allowsNoticeText)
        #expect(policy.relayProblem(URL(string: "wss://relay.example.com")!) == "The relay is disabled by your organization.")
    }

    @Test func policyRefusalStopsTheConnectLoop() {
        let decision = ConnectDecision.after(PolicyError.refused("The relay is disabled by your organization."))
        guard case let .stop(message) = decision else {
            Issue.record("policy refusal must stop, got \(decision)")
            return
        }
        #expect(message == "The relay is disabled by your organization.")
    }

    @Test func managedDictionaryFromUserDefaultsIsRead() throws {
        let defaults = UserDefaults(suiteName: "managed-\(UUID().uuidString)")!
        defaults.set(["version": 1, "disable_notice_text": true], forKey: ManagedPolicy.userDefaultsKey)
        let policy = ManagedPolicy.load(defaults: defaults)
        #expect(policy.managed && policy.failure == nil)
        #expect(policy.disableNoticeText)
        #expect(!policy.allowsNoticeText)
    }

    @Test func canonicalRelayComparisonBlocksBypasses() throws {
        let policy = try ManagedPolicy.parse(dict("""
        {
          "version": 1,
          "relay": {
            "managed_url": "wss://relay.corp.test/base",
            "deny_hosts": ["blocked.corp.test"],
            "deny_urls": ["wss://denied.corp.test:443/private/"]
          }
        }
        """))
        for same in [
            "wss://relay.corp.test/base",
            "wss://RELAY.CORP.TEST/base/",
            "wss://relay.corp.test.:443/base",
            "wss://relay.corp.test:443/base/",
        ] {
            #expect(policy.relayAllows(same), "\(same)")
        }
        for other in [
            "wss://relay.corp.test/base/other",
            "wss://relay.corp.test:8443/base",
        ] {
            #expect(!policy.relayAllows(other), "\(other)")
        }
        for denied in [
            "wss://BLOCKED.corp.test",
            "wss://blocked.corp.test.:443/",
            "wss://blocked.corp.test:8443/path",
            "wss://DENIED.corp.test.:443/private/",
        ] {
            #expect(!policy.relayAllows(denied), "\(denied)")
        }
        let allow = try ManagedPolicy.parse(dict("""
        {"version": 1, "relay": {"allow_hosts": ["relay.corp.test."], "allow_urls": ["wss://other.corp.test/base"]}}
        """))
        #expect(allow.relayAllows("wss://RELAY.CORP.TEST.:443/"))
        #expect(allow.relayAllows("wss://relay.corp.test:443/base"))
        #expect(allow.relayAllows("wss://OTHER.corp.test:443/base/"))
        #expect(!allow.relayAllows("wss://other.corp.test/other"))
    }

    @Test func strictIntegerBooleanAndControlCharacterParsing() {
        for bad in [
            #"{"version": true}"#,
            #"{"version": 1.0}"#,
            #"{"version": 1.5}"#,
            #"{"version": "1"}"#,
            #"{"version": 1, "disable_terminal": 1}"#,
            #"{"version": 1, "disable_terminal": 0}"#,
            #"{"version": 1, "disable_terminal": "true"}"#,
            #"{"version": 1, "relay": {"disabled": 1}}"#,
            #"{"version": 1, "terminal_control_minutes": 1.5}"#,
            #"{"version": 1, "terminal_control_minutes": 1441}"#,
            #"{"version": 1, "dialer": {"mode": "command", "command": "/bin/dialer\u0001"}}"#,
            #"{"version": 1, "relay": {"allow_hosts": ["relay.\u0000test"]}}"#,
        ] {
            #expect(throws: (any Error).self) { try ManagedPolicy.parse(dict(bad)) }
        }
        let good = try? ManagedPolicy.parse(dict("""
        {"version": 1, "terminal_control_minutes": 30, "dialer": {"mode": "command", "command": "/opt/dialer with space"}}
        """))
        #expect(good?.terminalControlMinutes == 30)
    }

    @Test func sharedPolicySnapshotEnforcesNoticeTextInExtension() throws {
        let store = ManagedPolicyStore(store: PolicyMemoryStore())
        let defaults = UserDefaults(suiteName: "ext-\(UUID().uuidString)")!
        #expect(!ManagedPolicyStore.noticeTextAllowed(defaults: defaults, store: store), "missing snapshot fails closed")
        #expect(store.publish(.unmanaged))
        #expect(store.readSnapshot()?.managed == false, "explicit unmanaged marker")
        #expect(ManagedPolicyStore.noticeTextAllowed(defaults: defaults, store: store))
        let allow = try ManagedPolicy.parse(dict(#"{"version": 1, "disable_notice_text": false}"#))
        #expect(store.publish(allow))
        #expect(ManagedPolicyStore.noticeTextAllowed(defaults: defaults, store: store))
        let blocked = try ManagedPolicy.parse(dict(#"{"version": 1, "disable_notice_text": true}"#))
        #expect(store.publish(blocked))
        #expect(!ManagedPolicyStore.noticeTextAllowed(defaults: defaults, store: store))
        let directOff = UserDefaults(suiteName: "direct-\(UUID().uuidString)")!
        directOff.set(["version": 1, "disable_notice_text": true], forKey: ManagedPolicy.userDefaultsKey)
        store.publish(.unmanaged)
        #expect(!ManagedPolicyStore.noticeTextAllowed(defaults: directOff, store: store), "direct deny wins")
        let directAllow = UserDefaults(suiteName: "direct-allow-\(UUID().uuidString)")!
        directAllow.set(["version": 1, "disable_notice_text": false], forKey: ManagedPolicy.userDefaultsKey)
        store.publish(blocked)
        #expect(!ManagedPolicyStore.noticeTextAllowed(defaults: directAllow, store: store), "shared deny wins")
        store.publish(.unmanaged)
        #expect(ManagedPolicyStore.noticeTextAllowed(defaults: directAllow, store: store))
        store.publish(.unmanaged)
        #expect(store.readSnapshot()?.managed == false)
    }

    @Test func damagedSharedSnapshotFailsClosed() {
        let memory = PolicyMemoryStore()
        memory.items[ManagedPolicyStore.account] = Data("{broken".utf8)
        let store = ManagedPolicyStore(store: memory)
        let defaults = UserDefaults(suiteName: "damaged-\(UUID().uuidString)")!
        #expect(!ManagedPolicyStore.noticeTextAllowed(defaults: defaults, store: store))
    }

    @Test func failedPolicyPublishDeletesSnapshotAndFailsClosed() throws {
        final class FailingStore: SecretStore {
            var items: [String: Data] = [:]
            func read(_ account: String) -> Data? { items[account] }
            func write(_ data: Data, account: String) throws {
                struct WriteFailed: Error {}
                throw WriteFailed()
            }
            func delete(_ account: String) { items[account] = nil }
        }
        let memory = FailingStore()
        let allow = try ManagedPolicy.parse(dict(#"{"version": 1, "disable_notice_text": false}"#))
        memory.items[ManagedPolicyStore.account] = ManagedPolicySnapshot.from(allow).encode()!
        let store = ManagedPolicyStore(store: memory)
        let defaults = UserDefaults(suiteName: "fail-\(UUID().uuidString)")!
        #expect(!store.publish(allow))
        #expect(memory.items[ManagedPolicyStore.account] == nil)
        #expect(!ManagedPolicyStore.noticeTextAllowed(defaults: defaults, store: store))
    }

    @Test func localControlExpiryEnforcesPhoneOnlyPolicy() throws {
        let policy = try ManagedPolicy.parse(dict("""
        {"version": 1, "terminal_control_minutes": 30, "disable_notice_text": false}
        """))
        let start = Date(timeIntervalSince1970: 1_000)
        #expect(!policy.localControlExpired(startedAt: start, now: start.addingTimeInterval(29 * 60)))
        #expect(policy.localControlExpired(startedAt: start, now: start.addingTimeInterval(30 * 60)))
        let noLimit = try ManagedPolicy.parse(dict(#"{"version": 1, "terminal_control_minutes": 0}"#))
        #expect(!noLimit.localControlExpired(startedAt: start, now: start.addingTimeInterval(86_400)))
    }

    @Test func policyLinesShowEffectiveDetails() throws {
        let policy = try ManagedPolicy.parse(dict("""
        {
          "version": 1, "disable_phone_page": true, "disable_terminal": true,
          "disable_notice_text": true, "terminal_control_minutes": 30,
          "relay": { "disabled": true, "allow_hosts": ["a.test"], "deny_urls": ["wss://b.test"] }
        }
        """))
        let lines = SettingsView.policyLines(policy).joined(separator: "\n")
        for expected in [
            "Relay connections: disabled", "Allowed relay hosts: a.test",
            "Denied relay URLs: wss://b.test", "Phone page: disabled",
            "Terminal access: disabled", "Full control expires after 30 minutes",
            "Notice text: off",
        ] {
            #expect(lines.contains(expected), "\(expected) missing in \(lines)")
        }
    }
}
