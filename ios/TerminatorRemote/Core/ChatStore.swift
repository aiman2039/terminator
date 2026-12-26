import Foundation

/// The turns of one agent chat. A turn with a known `index` replaces the
/// old one; turns older than `first` are dropped (the computer keeps 500).
struct ChatStore: Equatable {
    private(set) var turns: [UInt64: ChatTurn] = [:]
    private(set) var first: UInt64 = 0
    /// The agent state the computer sent last; Send and submit is bound to it.
    private(set) var agentState: String?
    private(set) var ended: String?
    /// True after the first `chat_turns` event (even when it has no turns).
    private(set) var hasLoaded = false
    /// Increments on each update so the view knows when to follow the newest turn.
    private(set) var revision = 0

    // Cached ordered views; rebuilt once per apply, never sorted in a view body.
    private var visibleCache: [ChatTurn] = []
    private var visibleAllCache: [ChatTurn] = []

    mutating func apply(_ new: [ChatTurn], first: UInt64, agentState: String?, statePresent: Bool = false) {
        hasLoaded = true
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
        rebuild()
    }

    mutating func end(_ reason: String) {
        ended = reason
        revision += 1
    }

    private mutating func rebuild() {
        let ordered = turns.values.sorted { $0.index < $1.index }
        visibleCache = ordered.filter { $0.role != "thinking" }
        visibleAllCache = ordered
        revision += 1
    }

    /// Turns in order. Thinking turns only when `showThinking`.
    func visible(showThinking: Bool) -> [ChatTurn] {
        showThinking ? visibleAllCache : visibleCache
    }

    /// Unified diff turns in order, for the read-only Review screen.
    var diffTurns: [ChatTurn] {
        visibleCache.filter { $0.role == "diff" && !($0.unified ?? "").isEmpty }
    }

    /// Whether Send presses Enter. Never at a permission prompt, which Enter
    /// could answer, or in a stopped agent. `whileWorking`: the computer takes
    /// it in every other state (`remote-chat-submit-v1`); an older one only
    /// while the agent waits or is done.
    func canSubmit(whileWorking: Bool) -> Bool {
        switch agentState {
        case "waiting_input", "completed": return true
        case "running", "unknown", "failed": return whileWorking
        default: return false
        }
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

    /// True for one chunk of keyboard input that no key makes, so it follows
    /// the paste rules: text of more than one byte with a line break, ^C or
    /// an escape in it (a clipboard suggestion, multi-line dictation). A
    /// single key, Return, Option+Return (ESC CR) and escape sequences of
    /// keys stay typed input.
    static func isPastedInput(_ bytes: some Collection<UInt8>) -> Bool {
        guard bytes.count > 1, let first = bytes.first else { return false }
        let lineBreak = bytes.contains { $0 == 0x0A || $0 == 0x0D }
        if first == 0x1B { return lineBreak && bytes.count > 2 }
        return lineBreak || bytes.contains { $0 == 0x03 || $0 == 0x1B }
    }
}
