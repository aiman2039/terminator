import Foundation
import Testing
@testable import TerminatorRemote

struct TermWireTests {
    private func json(_ request: TermRequest) throws -> [String: Any] {
        let data = try JSONSerialization.data(withJSONObject: request.object())
        return try #require(try JSONSerialization.jsonObject(with: data) as? [String: Any])
    }

    @Test func requestsUseTheDaemonFieldNames() throws {
        let open = try json(.termOpen(session: "s1", mode: "control", take: true, auth: "sig", openCtr: 3))
        #expect(open["op"] as? String == "term_open")
        #expect(open["open_ctr"] as? Int == 3)
        #expect(open["take"] as? Bool == true)
        let send = try json(.chatSend(chat: 2, text: "go", submit: false, state: "waiting_input"))
        #expect(send["op"] as? String == "chat_send")
        #expect(send["submit"] as? Bool == false)
        #expect(try json(.resume(stream: 1, resume: "r", lastOff: 9))["last_off"] as? Int == 9)
        #expect(try json(.ack(stream: 1, off: 5))["op"] as? String == "term_ack")
        #expect(try json(.create(project: "p"))["op"] as? String == "term_create")
        let add = try json(.projectAdd(path: "/tmp/new project"))
        #expect(add["op"] as? String == "project_add")
        #expect(add["path"] as? String == "/tmp/new project")
        #expect(try json(.chatClose(chat: 4))["chat"] as? Int == 4)
        #expect(TermCapability.projectAdd == "remote-project-add-v1")
    }

    @Test func hostsInfoAndOpenedDecode() throws {
        let text = #"{"id":1,"ok":true,"hosts":{"projects":[{"id":"p","name":"proj"}],"sessions":[{"id":"s","project":"p","label":"zsh","kind":"agent","agent":"claude","agent_state":"waiting_input","live":true,"rows":24,"cols":80,"desktop_attached":true,"chat":true}],"scope":"control"}}"#
        let message = try TermMessage.decode(Data(text.utf8))
        let hosts = try #require(message.hosts)
        #expect(hosts.canControl)
        #expect(hosts.projects.first?.remote == false)
        #expect(hosts.sessions.first?.desktopAttached == true)
        #expect(hosts.sessions.first?.controller == nil)
        let opened = try TermMessage.decode(Data(#"{"id":2,"ok":true,"opened":{"stream":5,"resume":"tok","mode":"view","rows":24,"cols":80,"size_owner":"desktop"}}"#.utf8)).opened
        #expect(opened?.stream == 5 && opened?.sizeOwner == "desktop")
    }

    @Test func noticesCarryTheSessionWhenSent() throws {
        let text = #"{"op":"notices","items":[{"id":"n","agent":"claude","project":"p","state":"waiting_input","created_ms":1,"session":"s1"}]}"#
        let message = try IncomingMessage.decode(Data(text.utf8))
        #expect(message.items?.first?.session == "s1")
    }

    @Test func terminalErrorsHavePlainText() {
        #expect(RemoteError.describe(RPCError.refused("busy")) == "Another iPhone controls this terminal.")
        #expect(RemoteError.describe(ChannelError.relay("rate_limited")) == RemoteError.rateLimitedText)
    }
}
