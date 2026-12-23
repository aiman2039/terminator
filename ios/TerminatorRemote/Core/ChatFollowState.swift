import CoreGraphics
import Foundation

/// Pure state for the chat scroll view: decides when to follow the newest
/// turn, counts unread turns while the user reads older ones, and tracks
/// whether the scroll position is near the bottom from content geometry.
struct ChatFollowState: Equatable {
    private(set) var isNearBottom = true
    private(set) var unread = 0
    private(set) var lastIndex: UInt64?
    private(set) var lastCount = 0
    private var lastContentHeight: CGFloat = 0
    private var lastOffset: CGFloat = 0
    /// True while a programmatic scroll to the newest turn is in flight.
    private var scrollTargetPending = false

    /// Reports scroll geometry in the scroll view's coordinate space. Content
    /// growth while pinned to the bottom keeps following; a real scroll away
    /// stops following until the user returns to the bottom.
    mutating func geometryChanged(
        bottom: CGFloat,
        viewportHeight: CGFloat,
        contentHeight: CGFloat,
        offset: CGFloat
    ) {
        let near = bottom <= viewportHeight + 80
        if near {
            isNearBottom = true
            unread = 0
            scrollTargetPending = false
        } else if scrollTargetPending {
            // The programmatic scroll has not reached the bottom yet.
        } else if isNearBottom, contentHeight > lastContentHeight + 0.5,
                  abs(offset - lastOffset) < 0.5 {
            // New content grew below a pinned viewport; followNewest scrolls next.
        } else {
            isNearBottom = false
        }
        lastContentHeight = contentHeight
        lastOffset = offset
    }

    /// Direct near-bottom update for callers without geometry.
    mutating func setNearBottom(_ near: Bool) {
        isNearBottom = near
        if near {
            unread = 0
            scrollTargetPending = false
        }
    }

    /// First appearance of the view, including a pane return with loaded turns.
    /// Returns true when the view must scroll to the newest turn.
    mutating func appeared(turns: [ChatTurn]) -> Bool {
        lastIndex = turns.last?.index
        lastCount = turns.count
        unread = 0
        guard !turns.isEmpty else { return false }
        scrollTargetPending = true
        return true
    }

    /// A pane return to an older turn: do not follow the newest one.
    mutating func returned(turns: [ChatTurn]) {
        lastIndex = turns.last?.index
        lastCount = turns.count
        unread = 0
        isNearBottom = false
        scrollTargetPending = false
    }

    /// Applies a new revision of the visible turns. Returns true when the view
    /// must scroll to the newest turn. While reading older turns, new turns
    /// only increase `unread` when `countUnread` is true.
    mutating func update(turns: [ChatTurn], countUnread: Bool) -> Bool {
        let newLast = turns.last?.index
        let newCount = turns.count
        var shouldScroll = false
        if lastIndex == nil || isNearBottom {
            if !turns.isEmpty {
                shouldScroll = true
                scrollTargetPending = true
            }
            unread = 0
        } else if countUnread, hasNewTurns(newLast: newLast, newCount: newCount) {
            unread += max(1, newCount - lastCount)
        }
        lastIndex = newLast
        lastCount = newCount
        return shouldScroll
    }

    /// The user tapped the "N new messages" chip.
    mutating func jumpedToBottom() {
        unread = 0
        isNearBottom = true
        scrollTargetPending = true
    }

    private func hasNewTurns(newLast: UInt64?, newCount: Int) -> Bool {
        if newCount > lastCount { return true }
        if newLast != lastIndex { return true }
        return false
    }
}
