import Foundation
import Testing
@testable import TerminatorRemote

private func cacheTurn(_ index: UInt64, _ role: String, _ text: String) -> ChatTurn {
    ChatTurn(index: index, role: role, text: text, tool: nil, path: nil, unified: nil)
}

struct ChatCacheTests {
    @Test func visibleTurnsAreCachedAndStayInOrder() {
        var store = ChatStore()
        #expect(!store.hasLoaded)
        #expect(store.visible(showThinking: false).isEmpty)
        store.apply(
            [
                cacheTurn(3, "assistant", "three"),
                cacheTurn(1, "user", "one"),
                cacheTurn(2, "thinking", "hmm"),
                cacheTurn(3, "assistant", "three again"),
            ],
            first: 0,
            agentState: "running"
        )
        #expect(store.hasLoaded)
        #expect(store.visible(showThinking: false).map(\.index) == [1, 3])
        #expect(store.visible(showThinking: false).last?.text == "three again")
        #expect(store.visible(showThinking: true).map(\.index) == [1, 2, 3])
        let revision = store.revision
        store.apply([cacheTurn(4, "user", "four")], first: 4, agentState: nil)
        #expect(store.revision == revision + 1)
        #expect(store.visible(showThinking: false).map(\.index) == [4])
        store.end("closed")
        #expect(store.revision == revision + 2)
        #expect(store.visible(showThinking: true).map(\.index) == [4])
    }

    @Test func diffTurnsFeedTheReviewScreen() {
        var store = ChatStore()
        store.apply(
            [
                ChatTurn(index: 1, role: "assistant", text: "changed", tool: nil, path: nil, unified: nil),
                ChatTurn(index: 2, role: "diff", text: nil, tool: nil, path: "a.swift", unified: "@@ -1 +1 @@\n-a\n+b"),
                ChatTurn(index: 3, role: "diff", text: nil, tool: nil, path: "empty", unified: ""),
            ],
            first: 0,
            agentState: "completed"
        )
        let turns = store.diffTurns
        #expect(turns.map(\.index) == [2])
        #expect(store.canSubmit(whileWorking: false))
    }
}
