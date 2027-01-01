import Foundation
import Testing
@testable import TerminatorRemote

struct PermissionMessageTests {
    private let noticesJSON = """
    {"op":"notices","capabilities":["permission-reply-v2"],"items":[
      {"id":"n1","agent":"claude","project":"web","state":"waiting_permission","created_ms":5,
       "permission":{"tool":"Bash","summary":"cargo test","event_seq":42}},
      {"id":"n2","agent":"codex","project":"web","state":"waiting_input","created_ms":4}
    ]}
    """

    @Test func noticesCarryThePromptAndCapabilities() throws {
        let message = try IncomingMessage.decode(Data(noticesJSON.utf8))
        #expect(message.capabilities == ["permission-reply-v2"])
        #expect(Capability.permissionReply == "permission-reply-v2")
        let items = try #require(message.items)
        #expect(items[0].permission == PermissionPrompt(tool: "Bash", summary: "cargo test", eventSeq: 42))
        #expect(items[0].permission?.truncated == false)
        #expect(items[1].permission == nil)
        #expect(AgentName.title(items[0]) == "Claude Code wants to run Bash")
    }

    @Test func agentNamesMatchTheComputerCatalog() {
        let names = [
            "claude": "Claude Code", "codex": "Codex", "connor": "Connor", "cursor": "Cursor",
            "grok": "Grok", "opencode": "OpenCode", "muse": "Muse Code", "pi": "Pi",
            "gemini": "Gemini CLI", "copilot": "Copilot CLI", "droid": "Factory Droid",
            "qwen": "Qwen Code",
        ]
        for (kind, name) in names {
            #expect(AgentName.display(kind) == name)
        }
        #expect(AgentName.display("custom") == "custom")
    }

    @Test func truncatedPromptIsDecodedAndAllowIsNotBuilt() throws {
        let json = """
        {"id":"n1","agent":"claude","project":"web","state":"waiting_permission",
         "permission":{"tool":"Bash","summary":"rm -rf …","event_seq":42,"truncated":true}}
        """
        let notice = try JSONDecoder().decode(Notice.self, from: Data(json.utf8))
        #expect(notice.permission?.truncated == true)
        #expect(PermissionChoice.allowOnce.request(for: notice, auth: "sig") == nil)
        #expect(PermissionChoice.deny.request(for: notice, auth: "sig") == .deny(notice: "n1", eventSeq: 42, auth: "sig"))
        #expect(PermissionOutcome.from(error: RPCError.refused("truncated")) == .failed(RemoteErrorText.text("truncated")))
    }

    @Test func allowAndDenySendTheNoticeEventSeqAndSignature() throws {
        let allow = try JSONSerialization.jsonObject(with: AppRequest.allow(notice: "n1", eventSeq: 42, auth: "sig").json(id: 7)) as? [String: AnyHashable]
        #expect(allow == ["id": 7, "op": "allow", "notice": "n1", "event_seq": 42, "auth": "sig"])
        let deny = try JSONSerialization.jsonObject(with: AppRequest.deny(notice: "n1", eventSeq: 42, auth: "sig").json(id: 8)) as? [String: AnyHashable]
        #expect(deny == ["id": 8, "op": "deny", "notice": "n1", "event_seq": 42, "auth": "sig"])
    }

    @Test func permissionAuthMessageBindsRoomHashNoticeEventAndChoice() {
        let h = Data([1, 2, 3])
        var payload = h
        payload.append(Data("n1".utf8))
        payload.append(0)
        payload.append(UInt64(42).bigEndianBytes)
        payload.append(1)
        let expected = RelayContext.bytes("permission", roomId: "room", payload)
        let signed = PermissionAuthMessage.bytes(
            roomId: "room", handshakeHash: h, notice: "n1", eventSeq: 42, allow: true
        )
        #expect(signed == expected)
        #expect(signed != PermissionAuthMessage.bytes(
            roomId: "room", handshakeHash: h, notice: "n1", eventSeq: 42, allow: false
        ))
    }

    @Test func choicesBuildRequestsOnlyForAPrompt() throws {
        let items = try #require(try IncomingMessage.decode(Data(noticesJSON.utf8)).items)
        #expect(PermissionChoice.allowOnce.request(for: items[0], auth: "sig") == .allow(notice: "n1", eventSeq: 42, auth: "sig"))
        #expect(PermissionChoice.deny.request(for: items[0], auth: "sig") == .deny(notice: "n1", eventSeq: 42, auth: "sig"))
        #expect(PermissionChoice.allowOnce.request(for: items[1], auth: "sig") == nil)
    }

    @Test func theScreenIsOfferedOnlyWithTheV2Capability() throws {
        let items = try #require(try IncomingMessage.decode(Data(noticesJSON.utf8)).items)
        #expect(PermissionGate.offers(items[0], capabilities: [Capability.permissionReply]))
        #expect(!PermissionGate.offers(items[0], capabilities: []))
        #expect(!PermissionGate.offers(items[0], capabilities: [Capability.legacyPermissionReply]))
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

    @Test func aTruncatedPromptStillOffersDenyOnly() throws {
        let json = """
        {"id":"n1","agent":"claude","project":"web","state":"waiting_permission",
         "permission":{"tool":"Bash","summary":"rm -rf …","event_seq":42,"truncated":true}}
        """
        let notice = try JSONDecoder().decode(Notice.self, from: Data(json.utf8))
        #expect(PermissionGate.offers(notice, capabilities: [Capability.permissionReply]))
        #expect(PermissionChoice.allowOnce.request(for: notice, auth: "sig") == nil)
        #expect(PermissionChoice.deny.request(for: notice, auth: "sig") == .deny(notice: "n1", eventSeq: 42, auth: "sig"))
    }

    @Test func anOlderDaemonSendsNoCapabilitiesOrPrompt() throws {
        let old = try IncomingMessage.decode(Data("{\"op\":\"notices\",\"items\":[{\"id\":\"n\",\"state\":\"waiting_permission\"}]}".utf8))
        #expect(old.capabilities == nil)
        #expect(old.items?.first?.permission == nil)
    }
}
