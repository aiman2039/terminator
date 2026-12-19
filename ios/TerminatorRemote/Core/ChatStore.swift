import Foundation

/// The turns of one agent chat. A turn with a known `index` replaces the
/// old one; turns older than `first` are dropped (the computer keeps 500).
struct ChatStore: Equatable {
    private(set) var turns: [UInt64: ChatTurn] = [:]
    private(set) var first: UInt64 = 0
    /// The agent state the computer sent last; Send and submit is bound to it.
    private(set) var agentState: String?
    private(set) var ended: String?

    mutating func apply(_ new: [ChatTurn], first: UInt64, agentState: String?, statePresent: Bool = false) {
        self.first = first
        for turn in new where turn.index >= first {
            turns[turn.index] = turn
        }
        turns = turns.filter { $0.key >= first }
        if let agentState {
            self.agentState = agentState
        } else if statePresent {
            self.agentState = nil
        }
    }

    mutating func end(_ reason: String) {
        ended = reason
    }

    /// Turns in order. Thinking turns only when `showThinking`.
    func visible(showThinking: Bool) -> [ChatTurn] {
        turns.values
            .filter { showThinking || $0.role != "thinking" }
            .sorted { $0.index < $1.index }
    }

    /// Send and submit presses Enter only while the agent waits or is done.
    var canSubmit: Bool {
        agentState == "waiting_input" || agentState == "completed"
    }
}

/// Chat composer text as the computer accepts it: at most 16 KiB, no
/// control characters other than line end and tab, carriage returns removed.
enum ChatText {
    static let maxBytes = 16 * 1024

    static func clean(_ text: String) -> String? {
        let scalars = text.unicodeScalars.filter { scalar in
            scalar == "\n" || scalar == "\t" || !CharacterSet.controlCharacters.contains(scalar)
        }
        var out = String(String.UnicodeScalarView(scalars))
        while out.utf8.count > maxBytes { out.removeLast() }
        return out.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? nil : out
    }
}

/// Paste rules: more than one line needs a confirmation on the phone; the
/// computer removes escapes and the end-of-paste marker and adds no Enter.
enum PasteText {
    static let maxBytes = 64 * 1024

    static func isMultiLine(_ text: String) -> Bool {
        var trimmed = Substring(text)
        while let last = trimmed.last, last == "\n" || last == "\r" || last == "\r\n" {
            trimmed = trimmed.dropLast()
        }
        return trimmed.contains { $0 == "\n" || $0 == "\r" || $0 == "\r\n" }
    }

    static func fits(_ text: String) -> Bool {
        !text.isEmpty && text.utf8.count <= maxBytes
    }
}
