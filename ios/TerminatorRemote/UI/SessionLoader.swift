import Combine
import SwiftUI

/// Loads the chat and terminal streams of one session. Each pane has its own
/// generation-guarded tracker and task: switching panes starts or reuses that
/// pane's own load and never waits on the other pane.
@MainActor
final class SessionLoader: ObservableObject {
    @Published private(set) var chatTracker = PaneLoadTracker()
    @Published private(set) var terminalTracker = PaneLoadTracker()
    @Published private(set) var chat: ChatModel?
    @Published private(set) var terminal: TerminalModel?
    /// The open chat's agent state, republished so the title badge follows it.
    @Published private(set) var chatAgentState: String?
    /// The session has an agent chat. Stays true once seen, so an open chat
    /// never loses its tab.
    @Published private(set) var hasChat: Bool
    private var chatStateWatch: AnyCancellable?
    private var chatEndWatch: AnyCancellable?
    private var terminalEndWatch: AnyCancellable?
    private var reloadTask: Task<Void, Never>?
    private var lastReopen: [Stream: Date] = [:]

    private let host: HostClient
    private let session: SessionInfo
    private let control: Bool
    private var chatTask: Task<Void, Never>?
    private var terminalTask: Task<Void, Never>?

    init(host: HostClient, opened: OpenedScreen) {
        self.host = host
        session = opened.session
        control = opened.control
        hasChat = opened.session.chat
    }

    var canControl: Bool {
        control && host.canControl
    }

    var fullControl: Bool {
        canControl && !session.viewOnly
    }

    /// Follows the computer's session list until an agent started in this
    /// terminal has a chat. Runs until then or until cancelled.
    func watchForChat() async {
        guard !session.viewOnly else { return }
        var watch = ChatWatch()
        while !hasChat, !Task.isCancelled {
            if host.status == .online,
               watch.shouldCheck(offset: terminal?.state.nextOff, now: Date()) {
                // A late answer to this check must not end the session.
                try? await host.loadHosts(closeOnTimeout: false)
            }
            guard !Task.isCancelled else { return }
            // Also sees a list that another screen or the slow poll loaded.
            if host.hostsInfo?.sessions.first(where: { $0.id == session.id })?.chat == true {
                hasChat = true
                return
            }
            try? await Task.sleep(for: ChatWatch.interval)
        }
    }

    func ensureChat(force: Bool = false) {
        guard chatTracker.needsLoad(hasModel: chat != nil, force: force) else { return }
        let generation = chatTracker.begin()
        chatTask?.cancel()
        chatTask = Task { @MainActor [weak self] in
            guard let self else { return }
            do {
                let model = try await self.host.openChat(self.session) { [weak self] stage in
                    self?.chatTracker.advance(to: stage, generation: generation)
                }
                guard !self.chatTracker.isStale(generation: generation) else {
                    model.close()
                    return
                }
                let previous = self.chat
                self.chat = model
                if previous !== model { previous?.close() }
                self.chatEndWatch = model.$store.map(\.ended).removeDuplicates()
                    .sink { [weak self] reason in
                        if Self.reopens(reason) { self?.reopenSoon(.chat) }
                    }
                self.chatStateWatch = model.$store.map(\.agentState).removeDuplicates()
                    .sink { [weak self] state in self?.chatAgentState = state }
                self.chatTracker.succeed(generation: generation)
                self.chatTask = nil
            } catch {
                guard !self.chatTracker.isStale(generation: generation) else { return }
                self.chatTracker.fail(generation: generation, message: RemoteError.describe(error))
                self.chatTask = nil
            }
        }
    }

    func ensureTerminal(take: Bool = false, force: Bool = false) {
        // Reuse a load that is already in flight; only Try again or Take
        // control (force) starts another open.
        if terminalTracker.isLoading { return }
        guard terminalTracker.needsLoad(hasModel: terminal != nil, force: take || force) else { return }
        let generation = terminalTracker.begin()
        terminalTask?.cancel()
        terminalTask = Task { @MainActor [weak self] in
            guard let self else { return }
            do {
                let opened = try await self.host.openTerminal(
                    self.session,
                    control: self.canControl,
                    take: take
                ) { [weak self] stage in
                    self?.terminalTracker.advance(to: stage, generation: generation)
                }
                guard !self.terminalTracker.isStale(generation: generation) else {
                    opened.close()
                    return
                }
                let previous = self.terminal
                self.terminal = opened
                self.terminalEndWatch = opened.$state.map(\.ended).removeDuplicates()
                    .sink { [weak self] reason in
                        if Self.reopens(reason) { self?.reopenSoon(.terminal) }
                    }
                self.terminalTracker.succeed(generation: generation)
                self.terminalTask = nil
                if previous !== opened { previous?.close() }
            } catch {
                guard !self.terminalTracker.isStale(generation: generation) else { return }
                self.terminalTracker.fail(generation: generation, message: RemoteError.describe(error))
                self.terminalTask = nil
            }
        }
    }

    func retryChat() {
        ensureChat(force: true)
    }

    func retryTerminal(take: Bool = false) {
        ensureTerminal(take: take, force: true)
    }

    enum Stream { case chat, terminal }

    /// The computer dropped the stream while the phone was away (locked or
    /// offline): open it again. Exits, revokes and scope changes stay ended.
    private static func reopens(_ reason: String?) -> Bool {
        reason == "gone"
    }

    private func reopenSoon(_ stream: Stream) {
        // At most one automatic reopen per stream every 30 s (no loops).
        let now = Date()
        if let last = lastReopen[stream], now.timeIntervalSince(last) < 30 { return }
        lastReopen[stream] = now
        Task { @MainActor [weak self] in
            // Let the end publish first; the reopen replaces the ended model.
            await Task.yield()
            self?.reload(stream)
        }
    }

    /// Reconnects when needed (waiting up to 10 s for the computer), then
    /// opens the stream again. The Refresh button and auto-reopen use it.
    func reload(_ stream: Stream) {
        reloadTask?.cancel()
        reloadTask = Task { @MainActor [weak self] in
            guard let self else { return }
            if self.host.status != .online {
                self.host.connect()
                for _ in 0..<40 where self.host.status != .online {
                    try? await Task.sleep(for: .milliseconds(250))
                    if Task.isCancelled { return }
                }
            }
            switch stream {
            case .chat: self.ensureChat(force: true)
            case .terminal: self.ensureTerminal(force: true)
            }
            self.reloadTask = nil
        }
    }

    func close() {
        reloadTask?.cancel()
        reloadTask = nil
        chatEndWatch = nil
        terminalEndWatch = nil
        chatTracker.reset()
        terminalTracker.reset()
        chatTask?.cancel()
        terminalTask?.cancel()
        chatTask = nil
        terminalTask = nil
        chatStateWatch = nil
        let openChat = chat
        let openTerminal = terminal
        chat = nil
        terminal = nil
        openChat?.close()
        openTerminal?.close()
    }
}

