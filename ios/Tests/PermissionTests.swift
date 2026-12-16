import Foundation
import Testing
@testable import TerminatorRemote

struct PermissionMessageTests {
    private let noticesJSON = """
    {"op":"notices","capabilities":["permission-reply-v1"],"items":[
      {"id":"n1","agent":"claude","project":"web","state":"waiting_permission","created_ms":5,
       "permission":{"tool":"Bash","summary":"cargo test","event_seq":42}},
      {"id":"n2","agent":"codex","project":"web","state":"waiting_input","created_ms":4}
    ]}
    """

    @Test func noticesCarryThePromptAndCapabilities() throws {
        let message = try IncomingMessage.decode(Data(noticesJSON.utf8))
        #expect(message.capabilities == ["permission-reply-v1"])
        let items = try #require(message.items)
        #expect(items[0].permission == PermissionPrompt(tool: "Bash", summary: "cargo test", eventSeq: 42))
        #expect(items[1].permission == nil)
        #expect(AgentName.title(items[0]) == "Claude Code wants to run Bash")
    }

    @Test func allowAndDenySendTheNoticeAndEventSeq() throws {
        let allow = try JSONSerialization.jsonObject(with: AppRequest.allow(notice: "n1", eventSeq: 42).json(id: 7)) as? [String: AnyHashable]
        #expect(allow == ["id": 7, "op": "allow", "notice": "n1", "event_seq": 42])
        let deny = try JSONSerialization.jsonObject(with: AppRequest.deny(notice: "n1", eventSeq: 42).json(id: 8)) as? [String: AnyHashable]
        #expect(deny == ["id": 8, "op": "deny", "notice": "n1", "event_seq": 42])
    }

    @Test func choicesBuildRequestsOnlyForAPrompt() throws {
        let items = try #require(try IncomingMessage.decode(Data(noticesJSON.utf8)).items)
        #expect(PermissionChoice.allowOnce.request(for: items[0]) == .allow(notice: "n1", eventSeq: 42))
        #expect(PermissionChoice.deny.request(for: items[0]) == .deny(notice: "n1", eventSeq: 42))
        #expect(PermissionChoice.allowOnce.request(for: items[1]) == nil)
    }

    @Test func theScreenIsOfferedOnlyWithTheCapability() throws {
        let items = try #require(try IncomingMessage.decode(Data(noticesJSON.utf8)).items)
        #expect(PermissionGate.offers(items[0], capabilities: [Capability.permissionReply]))
        #expect(!PermissionGate.offers(items[0], capabilities: []))
        #expect(!PermissionGate.offers(items[1], capabilities: [Capability.permissionReply]))
    }

    @Test func aStaleAnswerShowsTheRequestIsClosed() throws {
        let stale = try IncomingMessage.decode(Data("{\"id\":7,\"ok\":false,\"error\":\"stale\"}".utf8))
        #expect(stale.error == "stale")
        #expect(PermissionOutcome.from(error: RPCError.refused("stale")) == .closed)
        #expect(PermissionOutcome.from(error: RPCError.refused("not_found")) == .closed)
        let unsupported = PermissionOutcome.from(error: RPCError.refused("unsupported_agent"))
        #expect(unsupported == .failed("This agent cannot be answered from the iPhone. Nothing was sent."))
        #expect(PermissionChoice.allowOnce.doneText == "Allowed once.")
    }

    @Test func anOlderDaemonSendsNoCapabilitiesOrPrompt() throws {
        let old = try IncomingMessage.decode(Data("{\"op\":\"notices\",\"items\":[{\"id\":\"n\",\"state\":\"waiting_permission\"}]}".utf8))
        #expect(old.capabilities == nil)
        #expect(old.items?.first?.permission == nil)
    }
}
