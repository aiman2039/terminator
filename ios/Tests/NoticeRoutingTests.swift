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

    @Test func needsYouHasEveryWaitingAgentOncePerSession() {
        func item(_ id: String, _ state: String, session: String?, permission: PermissionPrompt? = nil) -> Notice {
            Notice(
                id: id, agent: "claude", project: "web", state: state, createdMs: 10, text: nil,
                permission: permission, session: session
            )
        }
        let a = NoticeHostSnapshot(
            id: "A",
            notices: [
                item("input", "waiting_input", session: "s1"),
                // The same agent: its answerable prompt wins.
                item("prompt", "waiting_permission", session: "s1", permission: prompt),
                item("other", "waiting_input", session: "s2"),
                item("done", "completed", session: "s3"),
            ],
            capabilities: [Capability.permissionReply],
            sessionIds: ["s1", "s2", "s3"]
        )
        // Same session id on another computer; no permission support; no session ids.
        let b = NoticeHostSnapshot(
            id: "B",
            notices: [
                item("b1", "waiting_permission", session: "s1", permission: prompt),
                item("b2", "waiting_input", session: nil),
                item("b3", "waiting_input", session: nil),
            ],
            capabilities: [],
            sessionIds: ["s1"]
        )
        let shown = NoticeInbox.needsYou(NoticeInbox.items(hosts: [a, b]), hosts: [a, b])
        #expect(shown.map(\.id) == ["A/prompt", "A/other", "B/b1", "B/b2", "B/b3"])
        #expect(NoticeInbox.needsYou([], hosts: []).isEmpty)
    }

    @Test func aSessionLabelOfAnOlderComputerIsNeverAnId() throws {
        func item(_ id: String, label: String) -> Notice {
            Notice(
                id: id, agent: "claude", project: "web", state: "waiting_input", createdMs: 10, text: nil,
                session: label, projectId: "p"
            )
        }
        func session(_ id: String, state: String = "waiting_input", agent: String = "claude") throws -> SessionInfo {
            let json = #"{"id":"\#(id)","project":"p","label":"x","kind":"agent","agent":"\#(agent)","agent_state":"\#(state)","live":true,"rows":24,"cols":80,"desktop_attached":false,"chat":true}"#
            return try JSONDecoder().decode(SessionInfo.self, from: Data(json.utf8))
        }
        let one = item("n1", label: "web")
        #expect(NoticeRules.sessionId(one, known: ["s1"]) == nil)
        #expect(NoticeRules.sessionId(item("n", label: "s1"), known: ["s1"]) == "s1")
        // Two agents with the same label stay two rows.
        let old = NoticeHostSnapshot(
            id: "A", notices: [one, item("n2", label: "web")], capabilities: [], sessionIds: ["s1", "s2"]
        )
        #expect(NoticeInbox.needsYou(NoticeInbox.items(hosts: [old]), hosts: [old]).count == 2)

        // One waiting session, one notice: the same agent, counted once.
        let waiting = try session("s1")
        #expect(NoticeRules.covered([waiting], by: [one]) == ["s1"])
        #expect(NoticeRules.covered([waiting, try session("s2", state: "running")], by: [one]) == ["s1"])
        // Not provable: both sessions stay visible.
        #expect(try NoticeRules.covered([waiting, session("s2")], by: [one]).isEmpty)
        #expect(try NoticeRules.covered([session("s1", agent: "codex")], by: [one]).isEmpty)
        // A newer computer names the session.
        #expect(try NoticeRules.covered([waiting, session("s2")], by: [item("n", label: "s2")]) == ["s2"])
    }

    @Test func replyIsOfferedOnlyWhileTheAgentWaitsForInput() {
        #expect(NoticeRules.canReply(notice("n", state: "waiting_input")))
        for state in ["waiting_permission", "completed", "failed", "running", ""] {
            #expect(!NoticeRules.canReply(notice("n", state: state)), "\(state)")
        }
        #expect(NoticeRules.isScreenTextOff(RPCError.refused("unsupported")))
        #expect(!NoticeRules.isScreenTextOff(RPCError.refused("not_found")))
        #expect(!NoticeRules.isScreenTextOff(RPCError.closed))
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

    @Test func dismissedNoticeStaysOutOfAStaleList() {
        let first = notice("n1", createdMs: 30)
        let second = notice("n2", createdMs: 20)
        #expect(DismissedNotices.filter([second, first], dismissed: ["n1"]).map(\.id) == ["n2"])
        #expect(DismissedNotices.filter([second, first], dismissed: []).map(\.id) == ["n2", "n1"])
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

/// Waits (at most 5 s) for a tap task to reach a state.
@MainActor
private func eventually(_ ready: () -> Bool) async -> Bool {
    for _ in 0..<500 {
        if ready() { return true }
        try? await Task.sleep(for: .milliseconds(10))
    }
    return ready()
}

@MainActor
struct NotificationTapRoutingTests {
    @Test func tapWithoutNoticeIdUsesTheNeutralFallbackEvenWhenNoticesExist() async throws {
        let model = try tapModel()
        let host = try #require(model.host(tapRoom))
        host.setStatusForTesting(.online)
        host.setNoticesForTesting([notice("n1")], capabilities: [])

        model.handleNotificationTap(userInfo: ["r": tapRoom])
        #expect(model.pendingTap == nil)
        #expect(model.inboxNotice == HostsModel.fallbackNoticeMessage)
        #expect(model.opening == nil)
    }

    @Test func missingNoticeUsesTheNeutralFallback() async throws {
        let model = try tapModel()
        let host = try #require(model.host(tapRoom))
        host.setStatusForTesting(.online)
        host.setNoticesForTesting([notice("n1")], capabilities: [])

        model.handleNotificationTap(userInfo: ["r": tapRoom, "notice": "missing"])
        await model.tapTask?.value
        #expect(model.pendingTap == nil && model.opening == nil)
        #expect(model.inboxNotice == HostsModel.fallbackNoticeMessage)
    }

    @Test func aSlowComputerKeepsTheTargetAndOpensItWhenItConnects() async throws {
        let model = try tapModel()
        let host = try #require(model.host(tapRoom))

        model.handleNotificationTap(userInfo: ["r": tapRoom, "notice": "n1"])
        #expect(await eventually { model.opening != nil })
        let target = try #require(model.pendingTap)
        #expect(target.kind == .notice("n1"))
        #expect(model.opening == target, "the opening screen waits")
        // The connection attempt fails; the target stays.
        #expect(await eventually { if case .offline = host.status { true } else { false } })
        #expect(model.opening == target && model.inboxNotice == nil)

        host.disconnect()
        host.setStatusForTesting(.online)
        host.setNoticesForTesting([notice("n1", state: "waiting_input")], capabilities: [])
        await model.tapTask?.value
        #expect(model.opening == nil)
        #expect(model.pendingTap == target, "the same screen shows the notice now")
        #expect(model.inboxNotice == nil)
    }

    @Test func cancelDropsTheTarget() async throws {
        let model = try tapModel()
        let host = try #require(model.host(tapRoom))
        model.handleNotificationTap(userInfo: ["r": tapRoom, "notice": "n1"])
        #expect(await eventually { model.opening != nil })
        let task = model.tapTask
        model.cancelOpening()
        host.disconnect()
        host.setStatusForTesting(.online)
        host.setNoticesForTesting([notice("n1")], capabilities: [])
        await task?.value
        #expect(model.opening == nil && model.pendingTap == nil && model.inboxNotice == nil)
    }

    @Test func aNewerTapReplacesTheWaitingOne() async throws {
        let model = try tapModel()
        let host = try #require(model.host(tapRoom))
        model.handleNotificationTap(userInfo: ["r": tapRoom, "notice": "n1"])
        #expect(await eventually { model.opening != nil })
        let first = model.tapTask
        model.handleNotificationTap(userInfo: ["r": tapRoom, "notice": "n2"])
        host.disconnect()
        host.setStatusForTesting(.online)
        host.setNoticesForTesting([notice("n1"), notice("n2")], capabilities: [])
        await first?.value
        await model.tapTask?.value
        #expect(model.pendingTap?.kind == .notice("n2"))
    }

    @Test func aLockedAppShowsNothingUntilTheUnlock() async throws {
        let model = try tapModel()
        let host = try #require(model.host(tapRoom))
        host.setStatusForTesting(.online)
        host.setNoticesForTesting([notice("n1")], capabilities: [])
        model.tapsHeld = true
        model.handleNotificationTap(userInfo: ["r": tapRoom, "notice": "n1"])
        try await Task.sleep(for: .milliseconds(250))
        #expect(model.pendingTap == nil && model.opening == nil && model.inboxNotice == nil)
        model.tapsHeld = false
        await model.tapTask?.value
        #expect(model.pendingTap?.kind == .notice("n1"))
    }

    @Test func blockedHostDoesNotConnectAndShowsTheNeutralFallback() async throws {
        let model = try tapModel(blocked: .revoked)
        let host = try #require(model.host(tapRoom))
        #expect(host.pairing.blocked == .revoked)

        model.handleNotificationTap(userInfo: ["r": tapRoom, "notice": "n1"])
        await model.tapTask?.value
        #expect(model.pendingTap == nil)
        #expect(model.inboxNotice == HostsModel.fallbackNoticeMessage)
        #expect(host.status == .idle)
    }

    @Test func aLiveNoticeOpensAndASecondTapOpensItAgain() async throws {
        let model = try tapModel()
        let host = try #require(model.host(tapRoom))
        host.setStatusForTesting(.online)
        host.setNoticesForTesting(
            [notice("n1", permission: prompt)],
            capabilities: [Capability.permissionReply]
        )
        model.handleNotificationTap(userInfo: ["r": tapRoom, "notice": "n1"])
        await model.tapTask?.value
        #expect(model.inboxNotice == nil && model.opening == nil)
        let first = try #require(model.pendingTap)
        #expect(first.hostId == tapRoom && first.kind == .notice("n1"))
        model.handleNotificationTap(userInfo: ["r": tapRoom, "notice": "n1"])
        await model.tapTask?.value
        #expect(model.pendingTap?.kind == first.kind && model.pendingTap != first)
    }

    @Test func aSessionTapPresentsTheSessionOnceConnected() async throws {
        let model = try tapModel()
        let host = try #require(model.host(tapRoom))
        let info = #"{"projects":[],"scope":"view","sessions":[{"id":"s1","project":"p","label":"a","kind":"agent","live":true,"rows":24,"cols":80,"desktop_attached":false,"chat":true}]}"#
        host.hostsInfo = try JSONDecoder().decode(HostsInfo.self, from: Data(info.utf8))
        host.setStatusForTesting(.online)

        model.handleNotificationTap(
            userInfo: ["r": tapRoom, "kind": PushKind.turnFinished, "session": "s1"]
        )
        await model.tapTask?.value
        #expect(model.pendingSession?.screen.session.id == "s1")
        #expect(model.pendingSession?.screen.control == false)
        #expect(model.opening == nil && model.pendingTap == nil && model.routeError == nil)

        model.open(TapTarget(hostId: tapRoom, kind: .session("gone")))
        await model.tapTask?.value
        #expect(model.pendingSession == nil)
        #expect(model.routeError == "This session is not open on the computer.")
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

        model.handleNotificationTap(
            userInfo: ["r": tapRoom, "kind": "worker_blocked", "board": "b1", "task": "t1"]
        )
        await model.tapTask?.value
        #expect(model.pendingSwarmRoute == SwarmRoute(hostId: tapRoom, board: "b1", task: "t1"))
        #expect(model.pendingTap == nil)
        #expect(model.inboxNotice == nil)
        #expect(model.selected == tapRoom)
    }

    @Test func swarmTapForAnUnknownComputerOpensNothing() async throws {
        let model = try tapModel()
        model.handleNotificationTap(userInfo: ["r": "other", "board": "b1"])
        await model.tapTask?.value
        #expect(model.pendingSwarmRoute == nil)
        #expect(model.routeError != nil)
    }

    @Test func finishedTurnForAnOfflineComputerWaitsForIt() async throws {
        let model = try tapModel()
        let host = try #require(model.host(tapRoom))

        model.handleNotificationTap(
            userInfo: ["r": tapRoom, "kind": PushKind.turnFinished, "session": "s1"]
        )
        #expect(await eventually { model.opening != nil })
        #expect(model.opening?.kind == .session("s1"))
        #expect(model.pendingTap == model.opening)
        #expect(model.inboxNotice == nil && model.routeError == nil && model.pendingSession == nil)
        model.cancelOpening()
        host.disconnect()
    }

    @Test func theBadgeFollowsNeedsYouWithOneRowPerSession() async throws {
        let model = try tapModel()
        let now = NowModel()
        var applied: [Int] = []
        model.applyBadge = { applied.append($0) }
        now.attach(model)
        let host = try #require(model.host(tapRoom))
        let info = #"{"projects":[],"scope":"view","sessions":[{"id":"s1","project":"p","label":"a","kind":"agent","agent_state":"waiting_input","live":true,"rows":24,"cols":80,"desktop_attached":false,"chat":true},{"id":"s2","project":"p","label":"b","kind":"agent","agent_state":"waiting_input","live":true,"rows":24,"cols":80,"desktop_attached":false,"chat":true}]}"#
        host.setStatusForTesting(.online)
        host.setNoticesForTesting([
            Notice(
                id: "w1", agent: "claude", project: "web", state: "waiting_input", createdMs: 1,
                text: nil, session: "s1"
            ),
            notice("d1", state: "completed"),
        ], capabilities: [TermCapability.terminal])
        host.hostsInfo = try JSONDecoder().decode(HostsInfo.self, from: Data(info.utf8))
        #expect(await eventually { now.counts.needsYou == 2 })
        #expect(model.needsYou.map(\.notice.id) == ["w1"])
        #expect(now.waiting.map(\.session.id) == ["s2"], "s1 already shows as its notice")
        #expect(applied.last == 2)
        host.setNoticesForTesting([], capabilities: [])
        #expect(await eventually { now.counts.needsYou == 0 })
        #expect(applied.last == 0)
    }
}
