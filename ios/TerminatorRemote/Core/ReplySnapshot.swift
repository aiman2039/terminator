import Foundation

struct ReplySnapshot: Identifiable {
    let id = UUID()
    let replies: [String]

    init(turns: [ChatTurn], agentState: String?) {
        let running = agentState == "running" || agentState == "waiting_permission"
        let end = running ? (turns.lastIndex { $0.role == "user" } ?? 0) : turns.count
        replies = turns[..<end].compactMap { turn in
            guard turn.role == "assistant", let text = turn.text,
                  !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return nil }
            return text
        }
    }
}
