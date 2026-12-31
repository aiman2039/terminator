import Foundation
import Testing
@testable import TerminatorRemote

struct ChatFindTests {
    private func turn(_ index: UInt64, _ role: String, _ text: String?, tool: ChatTool? = nil, path: String? = nil) -> ChatTurn {
        ChatTurn(index: index, role: role, text: text, tool: tool, path: path, unified: nil)
    }

    private var turns: [ChatTurn] {
        [
            turn(1, "user", "Fix the Updater"),
            turn(2, "assistant", "Looking at the updater schedule."),
            turn(3, "tool", nil, tool: ChatTool(name: "Read", summary: nil, inputPreview: nil, resultPreview: "fn updater_poll()", error: nil)),
            turn(4, "diff", nil, path: "crates/updater/src/schedule.rs"),
            turn(5, "assistant", "Done. Café menu fixed."),
        ]
    }

    @Test func matchesTextToolFoldedOutputAndPathsIgnoringCaseAndAccents() {
        #expect(ChatFind.matching("UPDATER", in: turns) == [1, 2, 3, 4])
        #expect(ChatFind.matching("cafe", in: turns) == [5])
        #expect(ChatFind.matching("   ", in: turns).isEmpty)
    }

    @Test func readerExcludesTheActiveReplyAndToolOutput() {
        let rows = turns + [turn(6, "user", "Next"), turn(7, "assistant", "Partial")]
        for state in ["running", "waiting_permission"] {
            #expect(ReplySnapshot(turns: rows, agentState: state).replies == ["Looking at the updater schedule.", "Done. Café menu fixed."])
        }
        #expect(ReplySnapshot(turns: rows, agentState: "completed").replies.last == "Partial")
        #expect(ReplySnapshot(turns: [], agentState: nil).replies.isEmpty)
    }

    @Test func aNewQueryStartsAtTheNewestMatchAndPreviousGoesUpThenWraps() {
        var find = ChatFind()
        #expect(find.search("updater", in: turns) == 4)
        #expect(find.label == "4 of 4")
        #expect(find.previous() == 3)
        #expect(find.previous() == 2)
        #expect(find.next() == 3)
        #expect(find.next() == 4)
        #expect(find.next() == 1, "wraps to the oldest")
        #expect(find.previous() == 4, "wraps to the newest")
    }

    @Test func noMatchesAndNoQueryLabels() {
        var find = ChatFind()
        #expect(find.label == "")
        #expect(find.search("missing", in: turns) == nil)
        #expect(find.label == "No matches")
        #expect(find.next() == nil)
        #expect(find.search("", in: turns) == nil)
        #expect(find.label == "")
    }

    @Test func newTurnsKeepTheCurrentMatchWithoutJumping() {
        var find = ChatFind()
        _ = find.search("updater", in: turns)
        _ = find.previous()
        let more = turns + [turn(6, "assistant", "Updater shipped.")]
        find.refresh(more)
        #expect(find.current == 3)
        #expect(find.label == "3 of 5")
        // A current match that no longer shows falls back to the newest.
        find.refresh(Array(turns.prefix(2)))
        #expect(find.current == 2)
    }
}
