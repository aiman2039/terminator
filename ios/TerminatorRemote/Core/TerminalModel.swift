import Foundation

/// One open terminal stream: feeds the terminal view, acks output, and
/// sends typed keys (Full control only).
@MainActor
final class TerminalModel: ObservableObject, Identifiable {
    @Published private(set) var state: TerminalStream
    let session: SessionInfo
    nonisolated let id: UInt32

    /// The terminal view: reset and feed. Output before the view is kept.
    var sink: ((TerminalAction) -> Void)? {
        didSet { flushBacklog() }
    }

    private weak var host: HostClient?
    private var backlog: [TerminalAction] = []
    private var keys = KeyBuffer()
    private var keyTask: Task<Void, Never>?
    private var ackTask: Task<Void, Never>?

    init(host: HostClient, session: SessionInfo, opened: Opened) {
        self.host = host
        self.session = session
        id = opened.stream
        state = TerminalStream(opened: opened)
    }

    func receive(_ frame: TermOutputFrame) {
        for action in state.receive(frame, now: Date()) {
            switch action {
            case let .ack(off):
                host?.post(.ack(stream: id, off: off))
            case .resync:
                // Pause and unpause: the computer sends a resync snapshot.
                host?.post(.pause(stream: id))
                host?.post(.unpause(stream: id))
            case .reset, .feed:
                deliver(action)
            }
        }
        scheduleAck()
    }

    func apply(_ event: TermMessage) {
        switch event.op {
        case "term_size":
            state.size(rows: event.rows ?? state.rows, cols: event.cols ?? state.cols, owner: event.sizeOwner ?? state.sizeOwner)
        case "term_mode":
            state.mode = event.mode ?? "view"
        case "term_end":
            end(event.reason ?? "closed")
        default:
            break
        }
    }

    func end(_ reason: String) {
        state.end(reason)
        keyTask?.cancel()
        ackTask?.cancel()
    }

    // MARK: Phone → computer

    /// Keys the user typed (Return included). Sent in 30 ms batches.
    func type(_ bytes: Data) {
        guard state.controls, !bytes.isEmpty else { return }
        keys.add(bytes, now: Date())
        guard keyTask == nil else { return }
        keyTask = Task { [weak self] in
            try? await Task.sleep(for: .milliseconds(30))
            self?.flushKeys()
        }
    }

    private func flushKeys() {
        keyTask = nil
        for frame in keys.take(stream: id, now: Date(), force: true) {
            host?.send(binary: frame)
        }
    }

    /// Paste: the caller confirms a multi-line paste first. Never adds Enter.
    func paste(_ text: String) async throws {
        guard state.controls, PasteText.fits(text) else { throw RPCError.refused("invalid") }
        flushKeys()
        _ = try await host?.termCall(.paste(stream: id, text: text))
    }

    /// Fit to phone: only when no desktop holds the size.
    func resize(rows: Int, cols: Int) async throws {
        guard state.canResize else { throw RPCError.refused("size_owned") }
        _ = try await host?.termCall(.resize(stream: id, rows: rows, cols: cols))
    }

    func setVisible(_ visible: Bool) {
        guard state.ended == nil else { return }
        if visible {
            state.unpause()
            host?.post(.unpause(stream: id))
        } else {
            state.pause()
            host?.post(.pause(stream: id))
        }
    }

    func close() {
        host?.post(.close(stream: id))
        host?.forgetStream(id)
        end("closed")
    }

    // MARK: Private

    private func deliver(_ action: TerminalAction) {
        guard let sink else {
            if action == .reset { backlog.removeAll() }
            backlog.append(action)
            return
        }
        sink(action)
    }

    private func flushBacklog() {
        guard let sink else { return }
        let pending = backlog
        backlog.removeAll()
        pending.forEach(sink)
    }

    private func scheduleAck() {
        guard ackTask == nil, state.unackedSince != nil else { return }
        ackTask = Task { [weak self] in
            try? await Task.sleep(for: .milliseconds(Int(TerminalStream.ackDelay * 1000)))
            guard let self else { return }
            self.ackTask = nil
            if let off = self.state.ackIfDue(now: Date()) { self.host?.post(.ack(stream: self.id, off: off)) }
        }
    }
}

/// One open agent chat: turns, and the composer (Full control only).
@MainActor
final class ChatModel: ObservableObject, Identifiable {
    @Published private(set) var store = ChatStore()
    let session: SessionInfo
    let resume: String
    let agent: String?
    nonisolated let id: UInt32
    private weak var host: HostClient?

    init(host: HostClient, session: SessionInfo, opened: Opened) {
        self.host = host
        self.session = session
        resume = opened.resume
        agent = opened.agent ?? session.agent
        id = opened.stream
    }

    func apply(_ event: TermMessage) {
        switch event.op {
        case "chat_turns":
            store.apply(event.turns ?? [], first: event.first ?? store.first, agentState: event.agentState)
        case "chat_end":
            end(event.reason ?? "closed")
        default:
            break
        }
    }

    func end(_ reason: String) {
        store.end(reason)
    }

    /// Typed into the agent. Enter only with `submit`, bound to the state shown.
    func send(_ text: String, submit: Bool) async throws {
        guard let clean = ChatText.clean(text), let state = store.agentState else {
            throw RPCError.refused("stale")
        }
        if submit, !store.canSubmit { throw RPCError.refused("stale") }
        _ = try await host?.termCall(.chatSend(chat: id, text: clean, submit: submit, state: state))
    }

    func close() {
        host?.post(.chatClose(chat: id))
        host?.forgetStream(id)
        end("closed")
    }
}
