import Combine
import Foundation

/// The unsent message of one session's chat, and where the user was reading.
/// `HostClient` keeps one per session, so it survives the pane switch and
/// closing the session. In memory only: it is never written to disk.
@MainActor
final class ChatDraft: ObservableObject {
    @Published var text = ""
    /// A send is in flight, also while another pane shows.
    @Published private(set) var sending = false
    /// The first turn on screen while the user reads older turns; nil at the
    /// newest one.
    private var readingTurn: UInt64?
    /// `readingTurn` when the chat was last hidden.
    private var returnTo: UInt64?
    /// Turns the scroll view has on screen now.
    private var shown: Set<UInt64> = []

    /// Adds Ask agent text below a draft the user already typed.
    func add(_ prompt: String) {
        text = text.isEmpty ? prompt : text + "\n" + prompt
    }

    /// Sends the text once. It is cleared only after success, and only when
    /// the user did not change it meanwhile.
    func send(_ work: (String) async throws -> Void) async throws {
        guard !sending else { return }
        let sent = text
        sending = true
        defer { sending = false }
        try await work(sent)
        if text == sent { text = "" }
    }

    func turnShown(_ index: UInt64) { shown.insert(index) }
    func turnHidden(_ index: UInt64) { shown.remove(index) }

    /// Call when the scroll position changes.
    func scrolled(nearBottom: Bool) {
        readingTurn = nearBottom ? nil : shown.min()
    }

    /// Call when the chat is hidden (another pane, or closed).
    func hidden() {
        returnTo = readingTurn
        readingTurn = nil
    }

    /// The turn to go back to when the chat shows again, if it is still
    /// loaded. Given once: a chat opened again starts at its newest turn.
    func returnTurn(in turns: [ChatTurn]) -> UInt64? {
        defer { returnTo = nil }
        guard let returnTo, turns.contains(where: { $0.index == returnTo }) else { return nil }
        return returnTo
    }
}
