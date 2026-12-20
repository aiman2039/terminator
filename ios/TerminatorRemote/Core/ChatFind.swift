import Foundation

/// Find in the chat: the turns whose text contains the query (ignoring case
/// and accents) and which one is current. A chat is read from the bottom,
/// so a new query starts at the newest match and Previous goes up.
struct ChatFind: Equatable {
    private(set) var query = ""
    /// Indexes of matching turns, oldest first.
    private(set) var matches: [UInt64] = []
    private(set) var current: UInt64?

    var isEmpty: Bool { query.trimmingCharacters(in: .whitespaces).isEmpty }

    /// "2 of 5", "No matches", or empty with no query.
    var label: String {
        if isEmpty { return "" }
        guard let current, let position = matches.firstIndex(of: current) else { return "No matches" }
        return "\(position + 1) of \(matches.count)"
    }

    /// A new query. Returns the turn to scroll to, if any.
    mutating func search(_ query: String, in turns: [ChatTurn]) -> UInt64? {
        self.query = query
        matches = Self.matching(query, in: turns)
        current = matches.last
        return current
    }

    /// The turns changed (new messages, thinking shown or hidden). Keeps the
    /// current match when it still matches and never scrolls.
    mutating func refresh(_ turns: [ChatTurn]) {
        matches = Self.matching(query, in: turns)
        if let current, matches.contains(current) { return }
        current = matches.last
    }

    /// The next newer match, wrapping to the oldest.
    mutating func next() -> UInt64? { step(1) }

    /// The next older match, wrapping to the newest.
    mutating func previous() -> UInt64? { step(-1) }

    private mutating func step(_ delta: Int) -> UInt64? {
        guard !matches.isEmpty else { return nil }
        let position = current.flatMap { matches.firstIndex(of: $0) } ?? (delta > 0 ? -1 : matches.count)
        current = matches[(position + delta + matches.count) % matches.count]
        return current
    }

    static func matching(_ query: String, in turns: [ChatTurn]) -> [UInt64] {
        let needle = query.trimmingCharacters(in: .whitespaces)
        guard !needle.isEmpty else { return [] }
        return turns.filter { turn in
            searchable(turn).contains { $0.range(of: needle, options: [.caseInsensitive, .diacriticInsensitive]) != nil }
        }.map(\.index)
    }

    /// Everything a turn shows, including a tool card's folded input and result.
    private static func searchable(_ turn: ChatTurn) -> [String] {
        [turn.text, turn.path, turn.tool?.name, turn.tool?.summary, turn.tool?.inputPreview, turn.tool?.resultPreview]
            .compactMap { $0 }
    }
}
