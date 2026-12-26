import Foundation
import Testing
@testable import TerminatorRemote

private func turn(_ index: UInt64, _ role: String, _ text: String) -> ChatTurn {
    ChatTurn(index: index, role: role, text: text, tool: nil, path: nil, unified: nil)
}

struct ChatStoreTests {
    @Test func turnsAreReplacedByIndexAndOldOnesDropped() {
        var store = ChatStore()
        store.apply([turn(1, "user", "hi"), turn(2, "assistant", "par")], first: 0, agentState: "running")
        store.apply([turn(2, "assistant", "partial done"), turn(3, "thinking", "hmm")], first: 2, agentState: nil)
        #expect(store.visible(showThinking: false).map(\.text) == ["partial done"])
        #expect(store.visible(showThinking: true).map(\.index) == [2, 3])
        #expect(store.agentState == "running", "old daemons omit state and keep the last one")
        store.apply([], first: 2, agentState: nil, statePresent: true)
        #expect(store.agentState == nil, "an explicit null clears the state")
    }

    @Test func submitInEveryStateButAPromptOrAStoppedAgent() {
        var store = ChatStore()
        #expect(!store.canSubmit(whileWorking: true))
        let states: [(String, old: Bool, new: Bool)] = [
            ("running", false, true), ("unknown", false, true), ("failed", false, true),
            ("waiting_permission", false, false), ("stopped", false, false),
            ("waiting_input", true, true), ("completed", true, true),
        ]
        for (state, old, new) in states {
            store.apply([], first: 0, agentState: state)
            #expect(store.canSubmit(whileWorking: false) == old, "\(state)")
            #expect(store.canSubmit(whileWorking: true) == new, "\(state)")
        }
    }

    @Test func chatTextAndPasteRules() {
        #expect(ChatText.clean("go\r\n\u{1b}[31m") == "go\n[31m")
        #expect(ChatText.clean(" \n ") == nil)
        #expect(ChatText.clean(String(repeating: "x", count: 20_000))?.utf8.count == ChatText.maxBytes)
        #expect(PasteText.isMultiLine("a\nb"))
        #expect(PasteText.isMultiLine("\na"))
        #expect(!PasteText.isMultiLine("one line\n"))
        #expect(!PasteText.fits(""))
        #expect(!PasteText.fits(String(repeating: "x", count: PasteText.maxBytes + 1)))
    }

    @Test func termCreatedDecodesItsRequest() throws {
        let message = try TermMessage.decode(
            Data(#"{"op":"term_created","request":7,"session":"s1"}"#.utf8)
        )
        #expect(message.op == "term_created")
        #expect(message.request == 7)
        #expect(message.session == "s1")
    }

    @Test func chatEventsDecode() throws {
        let json = #"{"op":"chat_turns","chat":4,"first":10,"agent_state":"waiting_input","turns":[{"index":10,"role":"tool","tool":{"name":"Bash","summary":"ls","input_preview":"ls","error":false}},{"index":11,"role":"diff","path":"a.rs","unified":"@@"}]}"#
        let message = try TermMessage.decode(Data(json.utf8))
        #expect(message.op == "chat_turns" && message.chat == 4 && message.first == 10)
        #expect(message.turns?.first?.tool?.name == "Bash")
        #expect(message.turns?.last?.unified == "@@")
        #expect(TermMessage.eventOps.contains("chat_turns"))
    }
}
