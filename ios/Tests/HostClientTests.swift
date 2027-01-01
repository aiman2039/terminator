import Foundation
import Testing
@testable import TerminatorRemote

private final class MemorySecretStore: SecretStore {
    var items: [String: Data] = [:]

    func read(_ account: String) -> Data? { items[account] }
    func write(_ data: Data, account: String) throws { items[account] = data }
    @discardableResult
    func delete(_ account: String) -> Bool {
        let had = items[account] != nil
        items[account] = nil
        return had
    }
}

private struct UnusedRelayEngine: RelayEngine {
    func makeSession(roomId: String, daemonFingerprint: Data) throws -> RelaySession {
        throw RelayEngineError.coreNotLinked
    }
}

private let testRoom = "AAAAAAAAAAAAAAAAAAAAAA"
private let testFingerprint = Data(count: 32)

private func makeTestPairing(blocked: PairingBlock? = nil) -> Pairing {
    Pairing(
        relayURL: URL(string: "wss://relay.example.com")!,
        roomId: testRoom,
        daemonFingerprint: testFingerprint,
        deviceId: "device",
        deviceName: "iPhone",
        keyBlob: Data([1, 2, 3]),
        pairedAt: Date(timeIntervalSince1970: 0),
        blocked: blocked
    )
}

private func makeTestStore(pairing: Pairing? = nil) throws -> HostStore {
    let store = HostStore(
        keychain: MemorySecretStore(),
        push: PushSecretsStore(store: MemorySecretStore())
    )
    if let pairing {
        try store.save(pairing, pushKey: Data(repeating: 7, count: 32))
    }
    return store
}

@MainActor
private func makeTestHost(blocked: PairingBlock? = nil) throws -> HostClient {
    HostClient(
        pairing: makeTestPairing(blocked: blocked),
        engine: UnusedRelayEngine(),
        store: try makeTestStore()
    )
}

private func testNotice(_ id: String) -> Notice {
    Notice(id: id, agent: "claude", project: "web", state: "waiting_input", createdMs: 10, text: nil)
}

private func decodeHostsInfo(_ project: String) throws -> HostsInfo {
    let json = #"{"projects":[{"id":"\#(project)","name":"\#(project)"}],"sessions":[],"scope":"control"}"#
    return try JSONDecoder().decode(HostsInfo.self, from: Data(json.utf8))
}

private actor LoadGate {
    private(set) var calls = 0
    private var waiters: [CheckedContinuation<HostsInfo, Error>] = []

    func fetch() async throws -> HostsInfo {
        calls += 1
        return try await withCheckedThrowingContinuation { waiters.append($0) }
    }

    func succeed(_ info: HostsInfo) {
        let pending = waiters
        waiters.removeAll()
        pending.forEach { $0.resume(returning: info) }
    }

    func fail(_ error: Error) {
        let pending = waiters
        waiters.removeAll()
        pending.forEach { $0.resume(throwing: error) }
    }
}

@MainActor
struct HostClientLoadHostsTests {
    @Test func concurrentCallersShareTheInFlightResult() async throws {
        let host = try makeTestHost()
        let gate = LoadGate()
        let expected = try decodeHostsInfo("one")

        let first = Task { try await host.loadHosts { try await gate.fetch() } }
        while !host.isLoadingHosts { await Task.yield() }
        while await gate.calls == 0 { await Task.yield() }

        var secondFinished = false
        let second = Task {
            try await host.loadHosts { try await gate.fetch() }
            secondFinished = true
        }
        try await Task.sleep(for: .milliseconds(20))
        #expect(await gate.calls == 1, "the second caller joins the in-flight load")
        #expect(!secondFinished, "the second caller waits for the shared result")
        #expect(host.hostsInfo == nil, "the second caller does not return an empty loading result")

        await gate.succeed(expected)
        try await first.value
        #expect(host.hostsInfo == expected)
        try await second.value
        #expect(secondFinished)
        #expect(host.hostsInfo == expected)
        #expect(!host.isLoadingHosts)
        #expect(await gate.calls == 1)
    }

    @Test func concurrentCallersShareFailureAndRetryLater() async throws {
        let host = try makeTestHost()
        let gate = LoadGate()

        let first = Task { try await host.loadHosts { try await gate.fetch() } }
        while !host.isLoadingHosts { await Task.yield() }
        while await gate.calls == 0 { await Task.yield() }
        let second = Task { try await host.loadHosts { try await gate.fetch() } }
        try await Task.sleep(for: .milliseconds(20))
        #expect(await gate.calls == 1)

        await gate.fail(RPCError.timeout)
        guard case .failure(let firstError) = await first.result else {
            Issue.record("first load should fail")
            return
        }
        guard case .failure(let secondError) = await second.result else {
            Issue.record("second load should fail")
            return
        }
        #expect((firstError as? RPCError) == .timeout)
        #expect((secondError as? RPCError) == .timeout)
        #expect(host.hostsInfo == nil)
        #expect(!host.isLoadingHosts)

        let recovered = try decodeHostsInfo("recovered")
        try await host.loadHosts { recovered }
        #expect(host.hostsInfo == recovered)
        #expect(!host.isLoadingHosts)
    }
}

@MainActor
struct HostClientOptimisticRemoveTests {
    @Test func successKeepsTheNoticeRemoved() async throws {
        let host = try makeTestHost()
        let first = testNotice("n1")
        let second = testNotice("n2")
        let third = testNotice("n3")
        host.setNoticesForTesting([first, second, third], capabilities: [])

        try await host.removeOptimistically(second) {}
        #expect(host.notices.map(\.id) == ["n1", "n3"])
    }

    @Test func errorRestoresTheNoticeAtItsOldIndex() async throws {
        let host = try makeTestHost()
        let first = testNotice("n1")
        let second = testNotice("n2")
        let third = testNotice("n3")
        host.setNoticesForTesting([first, second, third], capabilities: [])

        do {
            try await host.removeOptimistically(second) { throw RPCError.closed }
            Issue.record("expected the failed remove to throw")
        } catch let error as RPCError {
            #expect(error == .closed)
        }
        #expect(host.notices.map(\.id) == ["n1", "n2", "n3"])
    }

    @Test func newerNoticeDuringFailureStaysAndTheOldNoticeReturns() async throws {
        let host = try makeTestHost()
        let first = testNotice("n1")
        let second = testNotice("n2")
        let third = testNotice("n3")
        let newer = testNotice("n4")
        host.setNoticesForTesting([first, second, third], capabilities: [])

        do {
            try await host.removeOptimistically(second) {
                host.setNoticesForTesting([newer, first, third], capabilities: [])
                throw RPCError.timeout
            }
            Issue.record("expected the failed remove to throw")
        } catch let error as RPCError {
            #expect(error == .timeout)
        }
        #expect(host.notices.map(\.id) == ["n4", "n2", "n1", "n3"])
    }

    @Test func dismissKeepsTheNoticeHiddenFromAStaleList() async throws {
        let host = try makeTestHost()
        let first = testNotice("n1")
        let second = testNotice("n2")
        let third = testNotice("n3")
        host.setNoticesForTesting([first, second, third], capabilities: [])

        try await host.dismiss(second) {}
        host.setNoticesForTesting([first, second, third], capabilities: [])
        #expect(host.notices.map(\.id) == ["n1", "n3"])
    }

    @Test func notFoundDismissStaysHiddenAndAnotherErrorRestores() async throws {
        let host = try makeTestHost()
        let first = testNotice("n1")
        let second = testNotice("n2")
        let third = testNotice("n3")
        host.setNoticesForTesting([first, second, third], capabilities: [])

        try await host.dismiss(second) {
            throw RPCError.refusedMessage(code: "not_found", message: "gone")
        }
        host.setNoticesForTesting([first, second, third], capabilities: [])
        #expect(host.notices.map(\.id) == ["n1", "n3"])

        do {
            try await host.dismiss(third) { throw RPCError.timeout }
            Issue.record("expected the failed dismiss to throw")
        } catch let error as RPCError {
            #expect(error == .timeout)
        }
        host.setNoticesForTesting([first, second, third], capabilities: [])
        #expect(
            host.notices.map(\.id) == ["n1", "n3"],
            "a failed dismiss restores the notice while the first dismiss stays hidden"
        )
    }
}

@MainActor
struct HostClientPermissionTests {
    @Test func answerRejectsAChangedPromptBeforeSigning() async throws {
        let host = try makeTestHost()
        let old = Notice(
            id: "n1", agent: "claude", project: "web", state: "waiting_permission",
            createdMs: 10, text: nil,
            permission: PermissionPrompt(tool: "Bash", summary: "ls", eventSeq: 1)
        )
        let newer = Notice(
            id: "n1", agent: "claude", project: "web", state: "waiting_permission",
            createdMs: 10, text: nil,
            permission: PermissionPrompt(tool: "Bash", summary: "rm -rf build", eventSeq: 2)
        )
        host.setNoticesForTesting([newer], capabilities: [Capability.permissionReply])
        do {
            try await host.answer(old, .allowOnce)
            Issue.record("expected a stale refusal")
        } catch let error as RPCError {
            #expect(error == .refused("stale"))
        }
    }

    @Test func answerRejectsATruncatedPrompt() async throws {
        let host = try makeTestHost()
        let truncated = Notice(
            id: "n1", agent: "claude", project: "web", state: "waiting_permission",
            createdMs: 10, text: nil,
            permission: PermissionPrompt(tool: "Bash", summary: "rm -rf …", eventSeq: 1, truncated: true)
        )
        host.setNoticesForTesting([truncated], capabilities: [Capability.permissionReply])
        do {
            try await host.answer(truncated, .allowOnce)
            Issue.record("expected a truncated refusal")
        } catch let error as RPCError {
            #expect(error == .refused("truncated"))
        }
    }
}

@MainActor
struct HostClientPolicyTests {
    private func policy(_ json: String) throws -> ManagedPolicy {
        let object = try JSONSerialization.jsonObject(with: Data(json.utf8))
        return try ManagedPolicy.parse(#require(object as? [String: Any]))
    }

    @Test func refusedRelayDisconnectsAndShowsThePolicy() throws {
        for json in [
            #"{"version":1,"relay":{"disabled":true}}"#,
            #"{"version":1,"relay":{"managed_url":"wss://relay.corp.example"}}"#,
            #"{"version":1,"relay":{"deny_hosts":["relay.example.com"]}}"#,
        ] {
            let host = try makeTestHost()
            host.setStatusForTesting(.online)
            let opened = Opened(stream: 7, resume: "r", mode: "view", rows: 24, cols: 80, sizeOwner: "desktop", agent: nil)
            let session = SessionInfo(
                id: "s", project: "p", label: "zsh", kind: "shell", agent: nil, agentState: nil,
                live: true, rows: 24, cols: 80, desktopAttached: false, chat: false, controller: nil
            )
            let model = TerminalModel(host: host, session: session, opened: opened)
            host.terminals[7] = model
            let refused = try policy(json)
            host.policyDidChange(policy: refused)
            let problem = try #require(refused.relayProblem(host.pairing.relayURL))
            #expect(host.status == .offline(problem))
            #expect(host.terminals.isEmpty && model.state.ended != nil)
        }
    }

    @Test func allowedRelayKeepsTheConnection() throws {
        let host = try makeTestHost()
        host.setStatusForTesting(.online)
        host.policyDidChange(policy: try policy(#"{"version":1,"disable_notice_text":true}"#))
        #expect(host.status == .online)
    }
}

@MainActor
struct HostClientForgetTests {
    @Test func forgetClearsPushOnLiveRpcAndDeletesPins() async throws {
        let store = try makeTestStore(pairing: makeTestPairing())
        let host = HostClient(pairing: makeTestPairing(), engine: UnusedRelayEngine(), store: store)
        let pins = ProjectPins(host: testRoom)
        defer { pins.clear() }
        pins.toggle("p1")
        host.setStatusForTesting(.online)
        var cleared = false
        var statusDuringClear: LinkStatus?
        host.pushClearForTesting = {
            cleared = true
            statusDuringClear = host.status
        }
        await host.forget()
        #expect(cleared, "live connection receives the clear before disconnect")
        #expect(statusDuringClear == .online)
        #expect(host.status == .idle, "the connection is closed after the clear")
        #expect(pins.all().isEmpty, "pinned projects of the forgotten computer are deleted")
        #expect(store.load(testRoom) == nil)
    }

    @Test func forgetSkipsPushClearWhenOfflineOrBlocked() async throws {
        let offline = try makeTestHost()
        var offlineCleared = false
        offline.pushClearForTesting = { offlineCleared = true }
        await offline.forget()
        #expect(!offlineCleared, "offline host sends no clear")

        let blocked = try makeTestHost(blocked: .revoked)
        blocked.setStatusForTesting(.online)
        var blockedCleared = false
        blocked.pushClearForTesting = { blockedCleared = true }
        await blocked.forget()
        #expect(!blockedCleared, "blocked host sends no clear")
    }
}

@MainActor
struct TerminalSinkOwnerTests {
    private final class View: NSObject {}

    private func model(_ host: HostClient, stream: UInt32 = 7) -> TerminalModel {
        let opened = Opened(
            stream: stream, resume: "r", mode: "view", rows: 24, cols: 80,
            sizeOwner: "desktop", agent: nil
        )
        let session = SessionInfo(
            id: "s", project: "p", label: "zsh", kind: "shell", agent: nil, agentState: nil,
            live: true, rows: 24, cols: 80, desktopAttached: false, chat: false, controller: nil
        )
        return TerminalModel(host: host, session: session, opened: opened)
    }

    @Test func aTornDownViewDoesNotUnhookTheViewThatShowsTheModelNow() throws {
        let model = model(try makeTestHost())
        let old = View()
        let new = View()
        var oldFeeds = 0
        var newFeeds = 0
        model.bindSink(old) { _ in oldFeeds += 1 }
        model.bindSink(new) { _ in newFeeds += 1 }
        // SwiftUI can dismiss the old view after it built the next one.
        model.unbindSink(old)
        model.receive(TermOutputFrame(
            stream: 7, off: 0, flags: TermOutputFrame.snapshotStart, bytes: Data("hello".utf8)
        ))
        #expect(oldFeeds == 0)
        #expect(newFeeds > 0)
    }

    @Test func framesWaitInTheBacklogUntilAViewIsBound() throws {
        let model = model(try makeTestHost())
        let view = View()
        model.bindSink(view) { _ in }
        model.unbindSink(view)
        model.receive(TermOutputFrame(
            stream: 7, off: 0, flags: TermOutputFrame.snapshotStart, bytes: Data("hello".utf8)
        ))
        var feeds = 0
        model.bindSink(View()) { _ in feeds += 1 }
        #expect(feeds == 2, "the reset and the feed replay to the view that binds after")
    }

    @Test func adoptingAModelShowsOnlyItsOutput() async throws {
        let host = try makeTestHost()
        host.setStatusForTesting(.online)
        let old = model(host, stream: 7)
        let new = model(host, stream: 8)
        var texts: [ReaderContent] = []
        let coordinator = TerminalHost.Coordinator(
            model: old,
            bar: KeyBarState(),
            viewport: TerminalViewport(),
            phoneSize: .constant(nil),
            textScale: 1,
            readerActive: true,
            onScaleChange: { _ in },
            onPinchPreview: { _ in },
            onReaderText: { texts.append($0) },
            openLink: { _, _ in },
            askPaste: { _ in }
        )
        old.bindSink(coordinator) { [weak coordinator] action in coordinator?.apply(action) }
        old.receive(TermOutputFrame(
            stream: 7, off: 0, flags: TermOutputFrame.snapshotStart, bytes: Data("old session".utf8)
        ))
        coordinator.adopt(new)
        #expect(old.sink == nil)
        #expect(new.sink != nil)
        new.receive(TermOutputFrame(
            stream: 8, off: 0, flags: TermOutputFrame.snapshotStart, bytes: Data("new session".utf8)
        ))
        try await Task.sleep(for: .milliseconds(500))
        let text = try #require(texts.last).text
        #expect(text.contains("new session"))
        #expect(!text.contains("old session"), "the old model's output never reaches the Reader")
    }
}
