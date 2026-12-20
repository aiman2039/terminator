import Foundation
import Testing
@testable import TerminatorRemote

private func notice(
    _ id: String,
    state: String = "waiting_permission",
    createdMs: Int64? = 100,
    text: String? = nil,
    permission: PermissionPrompt? = nil
) -> Notice {
    Notice(
        id: id,
        agent: "claude",
        project: "web",
        state: state,
        createdMs: createdMs,
        text: text,
        permission: permission
    )
}

private let prompt = PermissionPrompt(tool: "Bash", summary: "cargo test", eventSeq: 7)

struct NoticeTapTests {
    @Test func readsOnlyTheHostAndNoticeId() {
        let tap = NoticeTap(userInfo: [
            "r": "roomA",
            "notice": "n1",
            "title": "private title",
            "body": "private notice text",
        ])
        #expect(tap == NoticeTap(hostId: "roomA", noticeId: "n1"))
        #expect(NoticeTap(userInfo: ["r": "roomA"]) == nil)
        #expect(NoticeTap(userInfo: ["notice": "n1"]) == nil)
        #expect(NoticeTap(userInfo: [:]) == nil)
        #expect(NoticeTap(userInfo: ["r": " ", "notice": "n1"]) == nil)
        #expect(NoticeTap(userInfo: ["r": "roomA", "notice": "  "]) == nil)
    }

    @Test func resolvesByHostAndNoticeIdOnly() {
        let answerable = NoticeHostSnapshot(
            id: "roomA",
            notices: [notice("n1", permission: prompt)],
            capabilities: [Capability.permissionReply]
        )
        let older = NoticeHostSnapshot(
            id: "roomB",
            notices: [Notice(
                id: "n1",
                agent: "codex",
                project: "api",
                state: "waiting_permission",
                createdMs: 50,
                text: nil,
                permission: prompt
            )],
            capabilities: []
        )
        #expect(
            NoticeRouteResolver.resolve(hostId: "roomA", noticeId: "n1", hosts: [answerable, older])
                == .permission(hostId: "roomA", noticeId: "n1")
        )
        #expect(
            NoticeRouteResolver.resolve(hostId: "roomB", noticeId: "n1", hosts: [answerable, older])
                == .peek(hostId: "roomB", noticeId: "n1")
        )
        #expect(NoticeRouteResolver.resolve(hostId: "roomA", noticeId: "gone", hosts: [answerable]) == .gone)
        #expect(NoticeRouteResolver.resolve(hostId: "roomC", noticeId: "n1", hosts: [answerable]) == .gone)
        #expect(NoticeRouteResolver.resolve(hostId: nil, noticeId: "n1", hosts: [answerable]) == .gone)
        #expect(NoticeRouteResolver.resolve(tap: nil, hosts: [answerable]) == .gone)
        #expect(
            NoticeRouteResolver.resolve(
                tap: NoticeTap(hostId: "roomA", noticeId: "n1"),
                hosts: [answerable]
            ) == .permission(hostId: "roomA", noticeId: "n1")
        )
    }

    @Test func staleOrMissingPermissionOpensPeek() {
        let snapshot = NoticeHostSnapshot(
            id: "roomA",
            notices: [
                notice("n1", state: "waiting_permission", permission: nil),
                notice("n2", state: "waiting_input", text: "done"),
            ],
            capabilities: [Capability.permissionReply]
        )
        #expect(
            NoticeRouteResolver.resolve(hostId: "roomA", noticeId: "n1", hosts: [snapshot])
                == .peek(hostId: "roomA", noticeId: "n1")
        )
        #expect(
            NoticeRouteResolver.resolve(hostId: "roomA", noticeId: "n2", hosts: [snapshot])
                == .peek(hostId: "roomA", noticeId: "n2")
        )
    }
}

struct NoticeInboxTests {
    @Test func sortsNewestFirstWithStableTieBreak() {
        let a = NoticeHostSnapshot(
            id: "A",
            notices: [
                notice("old", createdMs: 10),
                notice("tie", createdMs: 50),
            ],
            capabilities: []
        )
        let b = NoticeHostSnapshot(
            id: "B",
            notices: [notice("new", createdMs: 90), notice("tie", createdMs: 50)],
            capabilities: []
        )
        let items = NoticeInbox.items(hosts: [a, b])
        #expect(items.map(\.notice.id).prefix(2) == ["new", "tie"])
        // Tie breaks by host, then notice id.
        #expect(items[1].host == "A")
        #expect(items[2].host == "B")
        #expect(items.last?.notice.id == "old")
    }

    @Test func countsOnlyAnswerableNotices() {
        let a = NoticeHostSnapshot(
            id: "A",
            notices: [notice("n1", permission: prompt), notice("n2", state: "waiting_permission")],
            capabilities: [Capability.permissionReply]
        )
        let b = NoticeHostSnapshot(
            id: "B",
            notices: [notice("n3", permission: prompt), notice("n4", state: "running")],
            capabilities: []
        )
        #expect(NoticeInbox.answerableCount(hosts: [a, b]) == 1)
        #expect(NoticeInbox.answerableCount(hosts: []) == 0)
    }

    @Test func optimisticRollbackRestoresIndexAndKeepsNewNotices() {
        let first = notice("n1", createdMs: 30)
        let second = notice("n2", createdMs: 20)
        let third = notice("n3", createdMs: 10)
        let before = [first, second, third]
        let after = NoticeList.removing("n2", from: before)
        #expect(after.map(\.id) == ["n1", "n3"])
        let restored = NoticeList.restoring(second, at: 1, to: after)
        #expect(restored.map(\.id) == ["n1", "n2", "n3"])
        #expect(NoticeList.restoring(second, at: 1, to: before).map(\.id) == ["n1", "n2", "n3"])
        // A newer notice that arrived during the failed request stays.
        let newer = notice("n4", createdMs: 40)
        let withNewer = [newer, first, third]
        let merged = NoticeList.restoring(second, at: 1, to: withNewer)
        #expect(merged.map(\.id) == ["n4", "n2", "n1", "n3"])
    }

    @Test func plainStateWords() {
        #expect(NoticeStateText.text("waiting_permission") == "Needs permission")
        #expect(NoticeStateText.text("waiting_input") == "Needs input")
        #expect(NoticeStateText.text("completed") == "Done")
        #expect(NoticeStateText.text("some_new_state") == "Some new state")
    }
}

private final class TapMemoryStore: SecretStore {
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

private struct TapRelayEngine: RelayEngine {
    func makeSession(roomId: String, daemonFingerprint: Data) throws -> RelaySession {
        throw RelayEngineError.coreNotLinked
    }
}

private let tapRoom = "AAAAAAAAAAAAAAAAAAAAAA"

@MainActor
private func tapModel(blocked: PairingBlock? = nil) throws -> HostsModel {
    let pairing = Pairing(
        relayURL: URL(string: "wss://relay.example.com")!,
        roomId: tapRoom,
        daemonFingerprint: Data(count: 32),
        deviceId: "device",
        deviceName: "iPhone",
        keyBlob: Data([1, 2, 3]),
        pairedAt: Date(timeIntervalSince1970: 0),
        blocked: blocked
    )
    let store = HostStore(
        keychain: TapMemoryStore(),
        push: PushSecretsStore(store: TapMemoryStore())
    )
    try store.save(pairing, pushKey: Data(repeating: 7, count: 32))
    return HostsModel(engine: TapRelayEngine(), store: store)
}

@MainActor
struct NotificationTapRoutingTests {
    @Test func tapWithoutNoticeIdUsesTheNeutralFallbackEvenWhenNoticesExist() async throws {
        let model = try tapModel()
        let host = try #require(model.host(tapRoom))
        host.setStatusForTesting(.online)
        host.setNoticesForTesting([notice("n1")], capabilities: [])

        await model.handleNotificationTap(userInfo: ["r": tapRoom], timeout: .zero)
        #expect(model.pendingRoute == nil)
        #expect(model.inboxNotice == HostsModel.fallbackNoticeMessage)
        #expect(!model.resolvingNotificationTap)
    }

    @Test func missingNoticeUsesTheNeutralFallback() async throws {
        let model = try tapModel()
        let host = try #require(model.host(tapRoom))
        host.setStatusForTesting(.online)
        host.setNoticesForTesting([notice("n1")], capabilities: [])

        await model.handleNotificationTap(
            userInfo: ["r": tapRoom, "notice": "missing"],
            timeout: .zero
        )
        #expect(model.pendingRoute == nil)
        #expect(model.inboxNotice == HostsModel.fallbackNoticeMessage)
    }

    @Test func offlineHostAsksToConnectInsteadOfSayingGone() async throws {
        let model = try tapModel()
        let host = try #require(model.host(tapRoom))
        host.setStatusForTesting(.offline("The computer went offline."))
        host.setNoticesForTesting([notice("n1")], capabilities: [])

        await model.handleNotificationTap(
            userInfo: ["r": tapRoom, "notice": "n1"],
            timeout: .zero
        )
        #expect(model.pendingRoute == nil)
        #expect(model.inboxNotice == "Connect to the computer to open the notice.")
        try? await Task.sleep(for: .milliseconds(20))
        host.disconnect()
    }

    @Test func blockedHostDoesNotConnectAndShowsTheNeutralFallback() async throws {
        let model = try tapModel(blocked: .revoked)
        let host = try #require(model.host(tapRoom))
        #expect(host.pairing.blocked == .revoked)

        await model.handleNotificationTap(
            userInfo: ["r": tapRoom, "notice": "n1"],
            timeout: .zero
        )
        #expect(model.pendingRoute == nil)
        #expect(model.inboxNotice == HostsModel.fallbackNoticeMessage)
        #expect(host.status == .idle)
    }

    @Test func liveNoticeStillRoutesToPermission() async throws {
        let model = try tapModel()
        let host = try #require(model.host(tapRoom))
        host.setStatusForTesting(.online)
        host.setNoticesForTesting(
            [notice("n1", permission: prompt)],
            capabilities: [Capability.permissionReply]
        )

        await model.handleNotificationTap(
            userInfo: ["r": tapRoom, "notice": "n1"],
            timeout: .zero
        )
        #expect(model.inboxNotice == nil)
        #expect(model.pendingRoute == NoticeRoute(hostId: tapRoom, noticeId: "n1"))
        #expect(!model.resolvingNotificationTap)
    }
}

struct PushTapRouteTests {
    @Test func swarmPushRoutesByBoardAndTaskIdsOnly() {
        let route = PushTapRoute(userInfo: [
            "r": "roomA",
            "kind": "worker_blocked",
            "board": "b1",
            "task": "deploy",
            "title": "private title",
            "body": "private question",
        ])
        #expect(route == .swarm(SwarmRoute(hostId: "roomA", board: "b1", task: "deploy")))
        let board = PushTapRoute(userInfo: ["r": "roomA", "kind": "swarm_finished", "board": "b1"])
        #expect(board == .swarm(SwarmRoute(hostId: "roomA", board: "b1", task: nil)))
        #expect(PushTapRoute(userInfo: ["board": "b1"]) == nil, "no computer, no route")
    }

    @Test func finishedTurnOpensItsSessionAndNeedsYouKeepsTheNoticeRoute() {
        let finished = PushTapRoute(userInfo: [
            "r": "roomA", "kind": "turn_finished", "session": "s1", "notice": "n1",
        ])
        #expect(finished == .session(hostId: "roomA", sessionId: "s1"))
        let needsYou = PushTapRoute(userInfo: [
            "r": "roomA", "kind": "needs_you", "session": "s1", "notice": "n1",
        ])
        #expect(needsYou == nil)
        #expect(NoticeTap(userInfo: ["r": "roomA", "kind": "needs_you", "notice": "n1"]) != nil)
        // An old push (notice only) keeps the notice route.
        #expect(PushTapRoute(userInfo: ["r": "roomA", "notice": "n1"]) == nil)
    }
}

@MainActor
struct PushTapHostsModelTests {
    @Test func swarmTapSetsThePendingSwarmRouteWithoutTheNoticeFallback() async throws {
        let model = try tapModel()
        let host = try #require(model.host(tapRoom))
        host.setStatusForTesting(.online)

        await model.handleNotificationTap(
            userInfo: ["r": tapRoom, "kind": "worker_blocked", "board": "b1", "task": "t1"],
            timeout: .zero
        )
        #expect(model.pendingSwarmRoute == SwarmRoute(hostId: tapRoom, board: "b1", task: "t1"))
        #expect(model.pendingRoute == nil)
        #expect(model.inboxNotice == nil)
        #expect(model.selected == tapRoom)
    }

    @Test func swarmTapForAnUnknownComputerOpensNothing() async throws {
        let model = try tapModel()
        await model.handleNotificationTap(
            userInfo: ["r": "other", "board": "b1"],
            timeout: .zero
        )
        #expect(model.pendingSwarmRoute == nil)
        #expect(model.routeError != nil)
    }

    @Test func finishedTurnForAnOfflineComputerAsksToConnect() async throws {
        let model = try tapModel()
        let host = try #require(model.host(tapRoom))
        host.setStatusForTesting(.offline("The computer went offline."))

        await model.handleNotificationTap(
            userInfo: ["r": tapRoom, "kind": PushKind.turnFinished, "session": "s1"],
            timeout: .zero
        )
        #expect(model.inboxNotice == HostsModel.connectForSessionMessage)
        #expect(model.routeError == nil)
        #expect(model.presentedSession == nil)
        #expect(model.pendingRoute == nil)
        try? await Task.sleep(for: .milliseconds(20))
        host.disconnect()
    }

    @Test func badgeFollowsTheAnswerableCount() throws {
        let model = try tapModel()
        var applied: [Int] = []
        model.applyBadge = { applied.append($0) }
        let host = try #require(model.host(tapRoom))
        host.setNoticesForTesting(
            [notice("p1", permission: prompt), notice("w1", state: "waiting_input")],
            capabilities: [Capability.permissionReply]
        )
        #expect(model.answerableCount == 1)
        #expect(applied == [1])
        host.setNoticesForTesting([], capabilities: [Capability.permissionReply])
        #expect(applied == [1, 0])
    }
}
