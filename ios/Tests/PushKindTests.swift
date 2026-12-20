import Foundation
import Testing
@testable import TerminatorRemote

struct PushKindTests {
    @Test func decodesTheNewFieldsAndAnOldPayload() throws {
        let json = Data("""
        {"title":"Swarm · Ship it","kind":"worker_blocked","thread":"board:b1/task:t1",
         "board":"b1","task":"t1","badge":2,"future":"ignored"}
        """.utf8)
        let alert = try JSONDecoder().decode(PushAlert.self, from: json)
        #expect(alert.kind == PushKind.workerBlocked)
        #expect(alert.thread == "board:b1/task:t1")
        #expect(alert.board == "b1")
        #expect(alert.task == "t1")
        #expect(alert.session == nil)
        #expect(alert.badge == 2)
        #expect(alert.notice == nil && alert.body == nil)

        let old = try JSONDecoder().decode(PushAlert.self, from: Data(#"{"title":"t","notice":"n1"}"#.utf8))
        #expect(old == PushAlert(title: "t", body: nil, notice: "n1"))
        #expect(old.kind == nil && old.badge == nil)
    }

    @Test func sealedNewFieldsRoundTrip() throws {
        let key = Data(repeating: 3, count: 32)
        var alert = PushAlert(title: "claude", body: nil, notice: "n1")
        alert.kind = PushKind.needsYou
        alert.thread = "session:s1"
        alert.session = "s1"
        alert.badge = 1
        let payload = try PushCrypto.seal(alert, seq: 5, pushKey: key, roomId: "room", deviceId: "dev")
        let opened = try PushCrypto.open(payload: payload, pushKey: key, roomId: "room", deviceId: "dev")
        #expect(opened.alert == alert)
    }

    @Test func presentationKeepsIdsOnlyAndGroupsPerComputer() {
        var alert = PushAlert(title: "private title", body: "private body", notice: nil)
        alert.kind = PushKind.workerBlocked
        alert.thread = "board:b1/task:t1"
        alert.board = "b1"
        alert.task = "t1"
        alert.badge = 3
        let info = PushPresentation.userInfo(alert, room: "roomA")
        #expect(info["r"] as? String == "roomA")
        #expect(info["kind"] as? String == "worker_blocked")
        #expect(info["board"] as? String == "b1")
        #expect(info["task"] as? String == "t1")
        #expect(info["notice"] == nil && info["session"] == nil)
        #expect(info["title"] == nil && info["body"] == nil, "no alert text in userInfo")
        #expect(PushPresentation.threadIdentifier(alert, room: "roomA") == "roomA/board:b1/task:t1")
        #expect(PushPresentation.badge(alert) == NSNumber(value: 3))

        alert.board = String(repeating: "x", count: PushPresentation.maxIdLength + 1)
        alert.thread = nil
        alert.badge = -1
        #expect(PushPresentation.userInfo(alert, room: "roomA")["board"] == nil)
        #expect(PushPresentation.threadIdentifier(alert, room: "roomA") == "")
        #expect(PushPresentation.badge(alert) == nil)
    }

    @Test func genericBodyIsALocalStringPerKind() {
        #expect(PushPresentation.genericBody(kind: nil) == PushFallback.body)
        #expect(PushPresentation.genericBody(kind: PushKind.needsYou) == PushFallback.body)
        #expect(PushPresentation.genericBody(kind: PushKind.workerBlocked) == "A swarm task needs you")
        #expect(PushPresentation.genericBody(kind: PushKind.swarmFinished) == "Swarm finished")
        #expect(PushPresentation.genericBody(kind: PushKind.turnFinished) == "Turn finished")
        #expect(PushPresentation.genericBody(kind: "unknown") == PushFallback.body)
    }
}
