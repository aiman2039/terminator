import Foundation
import Testing
@testable import TerminatorRemote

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
        #expect(policy.relayAllows("wss://relay.corp.example/base"))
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
}
