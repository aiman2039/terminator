import Foundation
import Testing
@testable import TerminatorRemote

private func followTurn(_ index: UInt64) -> ChatTurn {
    ChatTurn(index: index, role: "assistant", text: "turn \(index)", tool: nil, path: nil, unified: nil)
}

struct ChatFollowStateTests {
    @Test func firstLoadAndPaneReturnScrollToTheNewestTurn() {
        var follow = ChatFollowState()
        let loaded = [followTurn(1), followTurn(2)]
        // First update with no previous position follows the newest turn.
        let firstUpdate = follow.update(turns: loaded, countUnread: true)
        #expect(firstUpdate)
        #expect(follow.unread == 0)
        #expect(follow.isNearBottom)

        // A pane return creates a new view state with the turns already loaded.
        var returned = ChatFollowState()
        let appeared = returned.appeared(turns: loaded)
        #expect(appeared)
        #expect(returned.lastIndex == 2)
        #expect(returned.lastCount == 2)
        let returnedUpdate = returned.update(turns: loaded + [followTurn(3)], countUnread: true)
        #expect(returnedUpdate)
        #expect(returned.unread == 0)

        var empty = ChatFollowState()
        let emptyAppeared = empty.appeared(turns: [])
        #expect(!emptyAppeared)
        let emptyUpdate = empty.update(turns: [followTurn(1)], countUnread: true)
        #expect(emptyUpdate)
    }

    @Test func scrollingUpKeepsPositionAndCountsUnreadTurns() {
        var follow = ChatFollowState()
        let initial = follow.update(turns: [followTurn(1), followTurn(2)], countUnread: true)
        #expect(initial)
        // Geometry at the bottom: content 1000 tall, viewport 500, offset 500.
        follow.geometryChanged(bottom: 500, viewportHeight: 500, contentHeight: 1000, offset: 500)
        #expect(follow.isNearBottom)

        // The user scrolls up: same content height, offset 0, bottom 1000.
        follow.geometryChanged(bottom: 1000, viewportHeight: 500, contentHeight: 1000, offset: 0)
        #expect(!follow.isNearBottom)

        // A new turn does not pull the reader to the bottom.
        let firstNew = follow.update(turns: [followTurn(1), followTurn(2), followTurn(3)], countUnread: true)
        #expect(!firstNew)
        #expect(follow.unread == 1)
        let secondNew = follow.update(
            turns: [followTurn(1), followTurn(2), followTurn(3), followTurn(4)],
            countUnread: true
        )
        #expect(!secondNew)
        #expect(follow.unread == 2)

        // Content growth below the viewport while reading older turns stays unread.
        follow.geometryChanged(bottom: 1200, viewportHeight: 500, contentHeight: 1200, offset: 0)
        #expect(!follow.isNearBottom)
        #expect(follow.unread == 2)

        // The chip jumps to the bottom and clears the count.
        follow.jumpedToBottom()
        #expect(follow.unread == 0)
        #expect(follow.isNearBottom)
        // During the programmatic scroll, temporary distance does not stop following.
        follow.geometryChanged(bottom: 900, viewportHeight: 500, contentHeight: 1200, offset: 300)
        #expect(follow.isNearBottom)
        follow.geometryChanged(bottom: 500, viewportHeight: 500, contentHeight: 1200, offset: 700)
        #expect(follow.isNearBottom)
        let afterJump = follow.update(
            turns: [followTurn(1), followTurn(2), followTurn(3), followTurn(4), followTurn(5)],
            countUnread: true
        )
        #expect(afterJump)
        #expect(follow.unread == 0)
    }

    @Test func contentGrowthWhileAtBottomKeepsFollowing() {
        var follow = ChatFollowState()
        let initial = follow.update(turns: [followTurn(1)], countUnread: true)
        #expect(initial)
        follow.geometryChanged(bottom: 500, viewportHeight: 500, contentHeight: 1000, offset: 500)
        #expect(follow.isNearBottom)

        // A new turn makes the content taller before the scroll lands.
        follow.geometryChanged(bottom: 1150, viewportHeight: 500, contentHeight: 1150, offset: 500)
        #expect(follow.isNearBottom, "content growth at the pinned offset is not a scroll away")
        let grown = follow.update(turns: [followTurn(1), followTurn(2)], countUnread: true)
        #expect(grown)
        #expect(follow.unread == 0)

        // The programmatic scroll is still in flight; stay pinned until it lands.
        follow.geometryChanged(bottom: 950, viewportHeight: 500, contentHeight: 1150, offset: 250)
        #expect(follow.isNearBottom)
        follow.geometryChanged(bottom: 500, viewportHeight: 500, contentHeight: 1150, offset: 650)
        #expect(follow.isNearBottom)
        #expect(follow.unread == 0)
    }

    @Test func thinkingToggleUpdatesTurnsWithoutCountingUnread() {
        var follow = ChatFollowState()
        let initial = follow.update(turns: [followTurn(1), followTurn(2)], countUnread: true)
        #expect(initial)
        follow.geometryChanged(bottom: 500, viewportHeight: 500, contentHeight: 1000, offset: 500)
        follow.geometryChanged(bottom: 1000, viewportHeight: 500, contentHeight: 1000, offset: 0)
        #expect(!follow.isNearBottom)

        // Hiding a turn changes the visible count but is not a new message.
        let hidden = follow.update(turns: [followTurn(1)], countUnread: false)
        #expect(!hidden)
        #expect(follow.unread == 0)
        // Turning thinking back on does not count the hidden turn as unread.
        let shownAgain = follow.update(
            turns: [followTurn(1), followTurn(2), followTurn(3)],
            countUnread: false
        )
        #expect(!shownAgain)
        #expect(follow.unread == 0)
        // A later real turn compares against the updated count.
        let later = follow.update(
            turns: [followTurn(1), followTurn(2), followTurn(3), followTurn(4)],
            countUnread: true
        )
        #expect(!later)
        #expect(follow.unread == 1)
    }
}
