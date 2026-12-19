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
