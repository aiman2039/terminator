import Foundation
import Testing
@testable import TerminatorRemote

private final class PolicyMemoryStore: SecretStore {
    var items: [String: Data] = [:]

    func read(_ account: String) -> Data? { items[account] }
    func write(_ data: Data, account: String) throws { items[account] = data }
    @discardableResult func delete(_ account: String) -> Bool { items[account] = nil; return true }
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

    @Test func onlyManagedAppConfigurationIsTrusted() throws {
        let defaults = UserDefaults(suiteName: "managed-config-\(UUID().uuidString)")!
        defaults.set(["version": 1, "disable_notice_text": true], forKey: "TerminatorManagedPolicy")
        #expect(!ManagedPolicy.load(defaults: defaults).managed, "top-level key is app-writable and ignored")
        defaults.set(["version": 1, "disable_notice_text": true], forKey: ManagedPolicy.userDefaultsKey)
        let policy = ManagedPolicy.load(defaults: defaults)
        #expect(policy.managed && policy.failure == nil && policy.disableNoticeText)
        let bad = UserDefaults(suiteName: "managed-config-bad-\(UUID().uuidString)")!
        bad.set("not a dictionary", forKey: ManagedPolicy.userDefaultsKey)
        let rejected = ManagedPolicy.load(defaults: bad)
        #expect(rejected.managed && rejected.failure != nil && !rejected.allowsNoticeText)
        let wrapped = UserDefaults(suiteName: "managed-config-wrap-\(UUID().uuidString)")!
        wrapped.set(
            ["TerminatorManagedPolicy": ["version": 1, "disable_notice_text": true]],
            forKey: ManagedPolicy.userDefaultsKey
        )
        #expect(ManagedPolicy.load(defaults: wrapped).disableNoticeText)
        let mixed = UserDefaults(suiteName: "managed-config-mixed-\(UUID().uuidString)")!
        mixed.set(
            ["TerminatorManagedPolicy": ["version": 1], "other": true],
            forKey: ManagedPolicy.userDefaultsKey
        )
        let mixedPolicy = ManagedPolicy.load(defaults: mixed)
        #expect(mixedPolicy.managed && mixedPolicy.failure != nil && !mixedPolicy.allowsNoticeText)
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
        #expect(!ManagedPolicyStore.noticeTextAllowed(defaults: directAllow, store: store), "unmanaged snapshot disagrees with direct policy")
        store.publish(allow)
        #expect(ManagedPolicyStore.noticeTextAllowed(defaults: directAllow, store: store))
        let now = Date(timeIntervalSince1970: 100_000)
        #expect(store.publish(allow, now: now))
        #expect(ManagedPolicyStore.noticeTextAllowed(defaults: directAllow, store: store, now: now.addingTimeInterval(60)))
        #expect(ManagedPolicyStore.noticeTextAllowed(
            defaults: directAllow,
            store: store,
            now: now.addingTimeInterval(86_400)
        ), "direct managed policy is current even when the snapshot is old")
        #expect(!ManagedPolicyStore.noticeTextAllowed(
            defaults: defaults,
            store: store,
            now: now.addingTimeInterval(ManagedPolicyStore.snapshotMaxAge + 1)
        ), "stale managed snapshot fails closed when extension cannot see MDM")
        #expect(store.publish(.unmanaged, now: now))
        #expect(ManagedPolicyStore.noticeTextAllowed(defaults: defaults, store: store, now: now.addingTimeInterval(60)))
        #expect(!ManagedPolicyStore.noticeTextAllowed(
            defaults: defaults,
            store: store,
            now: now.addingTimeInterval(ManagedPolicyStore.snapshotMaxAge + 1)
        ), "stale unmanaged snapshot fails closed without direct policy")
        #expect(store.readSnapshot()?.managed == false)
    }

    @Test func unmanagedToManagedTransitionFailsClosedInExtension() throws {
        let store = ManagedPolicyStore(store: PolicyMemoryStore())
        let unmanagedExtension = UserDefaults(suiteName: "ext-\(UUID().uuidString)")!
        let now = Date(timeIntervalSince1970: 200_000)
        #expect(store.publish(.unmanaged, now: now))
        #expect(ManagedPolicyStore.noticeTextAllowed(defaults: unmanagedExtension, store: store, now: now.addingTimeInterval(60)))
        let managedDisable = try ManagedPolicy.parse(dict(#"{"version": 1, "disable_notice_text": true}"#))
        let managedAllow = try ManagedPolicy.parse(dict(#"{"version": 1, "disable_notice_text": false}"#))
        let directDisable = UserDefaults(suiteName: "direct-\(UUID().uuidString)")!
        directDisable.set(["version": 1, "disable_notice_text": true], forKey: ManagedPolicy.userDefaultsKey)
        #expect(!ManagedPolicyStore.noticeTextAllowed(defaults: directDisable, store: store, now: now.addingTimeInterval(60)))
        let directAllow = UserDefaults(suiteName: "direct-allow-\(UUID().uuidString)")!
        directAllow.set(["version": 1, "disable_notice_text": false], forKey: ManagedPolicy.userDefaultsKey)
        #expect(!ManagedPolicyStore.noticeTextAllowed(defaults: directAllow, store: store, now: now.addingTimeInterval(60)), "unmanaged snapshot disagrees with direct managed policy")
        #expect(!ManagedPolicyStore.noticeTextAllowed(
            defaults: unmanagedExtension,
            store: store,
            now: now.addingTimeInterval(ManagedPolicyStore.snapshotMaxAge + 1)
        ), "old unmanaged marker after MDM change fails closed when no direct policy")
        #expect(store.publish(managedDisable, now: now))
        #expect(!ManagedPolicyStore.noticeTextAllowed(defaults: unmanagedExtension, store: store, now: now.addingTimeInterval(60)))
        #expect(store.publish(managedAllow, now: now))
        #expect(ManagedPolicyStore.noticeTextAllowed(defaults: unmanagedExtension, store: store, now: now.addingTimeInterval(60)))
        #expect(ManagedPolicyStore.noticeTextAllowed(defaults: directAllow, store: store, now: now.addingTimeInterval(60)))
        #expect(!ManagedPolicyStore.noticeTextAllowed(defaults: directDisable, store: store, now: now.addingTimeInterval(60)))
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
            @discardableResult func delete(_ account: String) -> Bool { items[account] = nil; return true }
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

    @Test func publishWriteFailureUsesFailClosedMarkerWhenDeleteFails() throws {
        final class MarkerStore: SecretStore {
            var items: [String: Data] = [:]
            var failNextWrites = 1
            var deleteSucceeds = false
            func read(_ account: String) -> Data? { items[account] }
            func write(_ data: Data, account: String) throws {
                struct WriteFailed: Error {}
                if failNextWrites > 0 {
                    failNextWrites -= 1
                    throw WriteFailed()
                }
                items[account] = data
            }
            @discardableResult func delete(_ account: String) -> Bool {
                guard deleteSucceeds else { return false }
                items[account] = nil
                return true
            }
        }
        let memory = MarkerStore()
        let allow = try ManagedPolicy.parse(dict(#"{"version": 1, "disable_notice_text": false}"#))
        let now = Date(timeIntervalSince1970: 100_000)
        memory.items[ManagedPolicyStore.account] = ManagedPolicySnapshot.from(allow, publishedAt: now).encode()!
        let store = ManagedPolicyStore(store: memory)
        let defaults = UserDefaults(suiteName: "marker-\(UUID().uuidString)")!
        #expect(!store.publish(allow, now: now))
        let snapshot = try #require(store.readSnapshot())
        #expect(snapshot.managed && snapshot.disableNoticeText)
        #expect(!ManagedPolicyStore.noticeTextAllowed(defaults: defaults, store: store, now: now))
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

    @MainActor
    @Test func hostPolicyChangeClosesStreamsAndClearsNoticeText() throws {
        final class DummyEngine: RelayEngine {
            func makeSession(roomId: String, daemonFingerprint: Data) throws -> RelaySession {
                throw RelayEngineError.coreNotLinked
            }
        }
        let pairing = Pairing(
            relayURL: URL(string: "wss://relay.corp.example")!,
            roomId: "AAAAAAAAAAAAAAAAAAAAAA",
            daemonFingerprint: Data(repeating: 0, count: 32),
            deviceId: "dev",
            deviceName: "iPhone",
            keyBlob: Data([1]),
            pairedAt: Date(timeIntervalSince1970: 0)
        )
        let host = HostClient(
            pairing: pairing,
            engine: DummyEngine(),
            store: HostStore(keychain: PolicyMemoryStore(), push: PushSecretsStore(store: PolicyMemoryStore()))
        )
        host.hostsInfo = HostsInfo(projects: [], sessions: [], scope: "control")
        host.setNotices(
            [Notice(
                id: "n1", agent: "claude", project: "p", state: "waiting_input", createdMs: 1,
                text: "private question", session: "s1", projectId: "p1"
            )],
            capabilities: ["remote-terminal-v1"]
        )
        #expect(host.notices.first?.text == "private question")
        #expect(host.notices.first?.session == "s1" && host.notices.first?.projectId == "p1")
        let session = SessionInfo(
            id: "s1", project: "p", label: "shell", kind: "shell", agent: nil, agentState: nil,
            live: true, rows: 24, cols: 80, desktopAttached: false, chat: false, controller: nil
        )
        let opened = Opened(stream: 1, resume: "r", mode: "control", rows: 24, cols: 80, sizeOwner: "none", agent: nil)
        let model = TerminalModel(host: host, session: session, opened: opened)
        host.terminals[1] = model
        #expect(model.state.controls)
        let deny = try ManagedPolicy.parse(dict("""
        {"version": 1, "disable_terminal": true, "disable_notice_text": true}
        """))
        host.policyDidChange(policy: deny)
        #expect(host.terminals.isEmpty, "policy change closes control streams")
        #expect(model.state.ended == "scope")
        #expect(host.notices.first?.text == nil, "loaded notice text is cleared")
        #expect(host.notices.first?.session == nil && host.notices.first?.projectId == nil)
        #expect(host.reviewPolicyEpoch == 1, "policy change clears review cache")
    }

    @MainActor
    @Test func noticeMetadataFollowsPolicyAndPolicyChangeClearsReviewCache() throws {
        final class DummyEngine: RelayEngine {
            func makeSession(roomId: String, daemonFingerprint: Data) throws -> RelaySession {
                throw RelayEngineError.coreNotLinked
            }
        }
        let pairing = Pairing(
            relayURL: URL(string: "wss://relay.corp.example")!,
            roomId: "AAAAAAAAAAAAAAAAAAAAAA",
            daemonFingerprint: Data(repeating: 0, count: 32),
            deviceId: "dev",
            deviceName: "iPhone",
            keyBlob: Data([1]),
            pairedAt: Date(timeIntervalSince1970: 0)
        )
        let host = HostClient(
            pairing: pairing,
            engine: DummyEngine(),
            store: HostStore(keychain: PolicyMemoryStore(), push: PushSecretsStore(store: PolicyMemoryStore()))
        )
        host.hostsInfo = HostsInfo(projects: [], sessions: [], scope: "control")
        let notice = Notice(
            id: "n1", agent: "claude", project: "p", state: "waiting_input", createdMs: 1,
            text: "private question", session: "s1", projectId: "p1"
        )
        let allow = try ManagedPolicy.parse(dict(#"{"version": 1}"#))
        let denyTerminal = try ManagedPolicy.parse(dict(#"{"version": 1, "disable_terminal": true}"#))
        let denyText = try ManagedPolicy.parse(dict(#"{"version": 1, "disable_notice_text": true}"#))

        host.setNotices([notice], capabilities: ["remote-terminal-v1"], policy: denyTerminal)
        #expect(host.notices.first?.text == "private question")
        #expect(host.notices.first?.session == nil && host.notices.first?.projectId == nil)

        host.setNotices([notice], capabilities: ["remote-terminal-v1"], policy: denyText)
        #expect(host.notices.first?.text == nil)
        #expect(host.notices.first?.session == "s1" && host.notices.first?.projectId == "p1")

        host.setNotices([notice], capabilities: ["remote-terminal-v1"], policy: allow)
        let epoch = host.reviewPolicyEpoch
        host.policyDidChange(policy: denyTerminal)
        #expect(host.reviewPolicyEpoch == epoch + 1)
        #expect(host.notices.first?.session == nil && host.notices.first?.projectId == nil)
        #expect(host.notices.first?.text == "private question")

        host.setNotices([notice], capabilities: ["remote-terminal-v1"], policy: allow)
        host.policyDidChange(policy: denyText)
        #expect(host.reviewPolicyEpoch == epoch + 1, "notice-only policy keeps review cache")
        #expect(host.notices.first?.text == nil)
        #expect(host.notices.first?.session == "s1" && host.notices.first?.projectId == "p1")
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
