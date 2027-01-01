import Foundation

/// One open terminal stream: feeds the terminal view, acks output, and
/// sends typed keys (Full control only).
@MainActor
final class TerminalModel: ObservableObject, Identifiable {
    @Published private(set) var state: TerminalStream
    let session: SessionInfo
    let reflow: Bool
    nonisolated let id: UInt32

    /// The terminal view: reset and feed. Output before the view is kept.
    private(set) var sink: ((TerminalAction) -> Void)? {
        didSet { flushBacklog() }
    }

    /// The terminal view that feeds this model now, so a view SwiftUI tears
    /// down after building the next one never unhooks the newer view.
    private weak var sinkOwner: AnyObject?

    func bindSink(_ owner: AnyObject, _ sink: @escaping (TerminalAction) -> Void) {
        sinkOwner = owner
        self.sink = sink
    }

    func unbindSink(_ owner: AnyObject) {
        guard sinkOwner === owner else { return }
        sinkOwner = nil
        sink = nil
    }

    private weak var host: HostClient?
    private var backlog: [TerminalAction] = []
    private var keys = KeyBuffer()
    private var keyTask: Task<Void, Never>?
    private var ackTask: Task<Void, Never>?
    private var desiredSize: (rows: Int, cols: Int)?
    private var lastSize: (rows: Int, cols: Int)?
    private var resizeTask: Task<Void, Never>?

    init(host: HostClient, session: SessionInfo, opened: Opened, reflow: Bool = false) {
        self.host = host
        self.session = session
        self.reflow = reflow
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
            let rows = event.rows ?? state.rows
            let cols = event.cols ?? state.cols
            state.size(rows: rows, cols: cols, owner: event.sizeOwner ?? state.sizeOwner)
            if desiredSize?.rows == rows && desiredSize?.cols == cols {
                desiredSize = nil
            }
        case "term_mode":
            state.mode = event.mode ?? "view"
            if !state.controls {
                resizeTask?.cancel()
                resizeTask = nil
                desiredSize = nil
            }
        case "term_end":
            end(event.reason ?? "closed")
        default:
            break
        }
    }

    /// Applies a successful `resume` answer (mode, size, size owner).
    func resumed(_ opened: Opened) {
        state.applyResumed(opened)
        if !state.controls {
            resizeTask?.cancel()
            resizeTask = nil
            desiredSize = nil
        } else if let desired = desiredSize, desired.rows == state.rows && desired.cols == state.cols {
            desiredSize = nil
        }
        if state.reclaimsSizeAfterResume(reflow: reflow, hasPhoneSize: lastSize != nil),
           host?.canControl == true, let size = lastSize {
            reclaimSize(size)
        } else if state.needsSnapshotAfterResume {
            host?.post(.unpause(stream: id))
        }
    }

    /// The computer gave the PTY back to the desktop size while the phone
    /// was away (background, lock, network) and replayed output drawn for
    /// that size, and the view's grid did not change, so nothing resized it
    /// back. Do what Refresh does without Face ID: a fresh snapshot (pause
    /// and unpause; output until then is dropped), then the phone size, so
    /// the program redraws for the phone. A pause gives the desktop its size
    /// back, so the resize must come after it.
    private func reclaimSize(_ size: (rows: Int, cols: Int)) {
        resizeTask?.cancel()
        resizeTask = nil
        state.unpause()
        host?.post(.pause(stream: id))
        host?.post(.unpause(stream: id))
        desiredSize = size
        resizeTask = Task { [weak self] in
            try? await Task.sleep(for: .milliseconds(120))
            guard !Task.isCancelled, let self else { return }
            // A layout may have cleared the wish as already met: the shown
            // size is stale here, so send it anyway.
            if self.desiredSize == nil { self.desiredSize = size }
            await self.sendDesiredSize(force: true)
        }
    }

    func end(_ reason: String) {
        state.end(reason)
        keyTask?.cancel()
        ackTask?.cancel()
        resizeTask?.cancel()
        resizeTask = nil
        desiredSize = nil
    }

    // MARK: Phone → computer

    /// Keys the user typed (Return included). Sent in 30 ms batches.
    func type(_ bytes: Data) {
        guard state.controls, host?.canControl == true, !bytes.isEmpty else { return }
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
        guard host?.canControl == true else {
            throw PolicyError.refused("Full control is not allowed by policy now.")
        }
        guard state.controls, PasteText.fits(text) else { throw RPCError.refused("invalid") }
        flushKeys()
        _ = try await host?.termCall(.paste(stream: id, text: text))
    }

    /// Fit to phone: only when no desktop holds the size.
    func resize(rows: Int, cols: Int) async throws {
        guard host?.canControl == true else {
            throw PolicyError.refused("Full control is not allowed by policy now.")
        }
        guard reflow || state.canResize else { throw RPCError.refused("size_owned") }
        _ = try await host?.termCall(.resize(stream: id, rows: rows, cols: cols))
    }

    /// Reflows the PTY to the phone after a layout or text-size change.
    /// Rapid changes (keyboard, rotation) coalesce into one resize.
    func requestResize(rows: Int, cols: Int) {
        guard reflow, state.controls, state.ended == nil, host?.canControl == true else { return }
        guard rows >= 4, cols >= 10 else { return }
        lastSize = (rows, cols)
        guard !state.paused else {
            resizeTask?.cancel()
            resizeTask = nil
            desiredSize = nil
            return
        }
        guard state.rows != rows || state.cols != cols else {
            desiredSize = nil
            return
        }
        guard desiredSize?.rows != rows || desiredSize?.cols != cols else { return }
        desiredSize = (rows, cols)
        resizeTask?.cancel()
        resizeTask = Task { [weak self] in
            try? await Task.sleep(for: .milliseconds(120))
            guard !Task.isCancelled else { return }
            await self?.sendDesiredSize()
        }
    }

    /// `force` sends even when the last known size matches: after a
    /// reconnect that size may be stale (the desktop got its size back).
    private func sendDesiredSize(force: Bool = false) async {
        guard host?.canControl == true, let size = desiredSize, reflow, state.controls,
              state.ended == nil, !state.paused else { return }
        if !force && state.rows == size.rows && state.cols == size.cols {
            desiredSize = nil
            return
        }
        do {
            try await resize(rows: size.rows, cols: size.cols)
            if desiredSize?.rows == size.rows && desiredSize?.cols == size.cols {
                desiredSize = nil
            }
        } catch {
            desiredSize = nil
        }
    }

    func setVisible(_ visible: Bool) {
        guard state.ended == nil else { return }
        if visible {
            state.unpause()
            host?.post(.unpause(stream: id))
            if reflow, let size = lastSize {
                desiredSize = (size.rows, size.cols)
                resizeTask?.cancel()
                resizeTask = Task { [weak self] in
                    try? await Task.sleep(for: .milliseconds(180))
                    guard !Task.isCancelled else { return }
                    await self?.sendDesiredSize()
                }
            }
        } else {
            state.pause()
            resizeTask?.cancel()
            resizeTask = nil
            desiredSize = nil
            host?.post(.pause(stream: id))
        }
    }

    /// Closes this stream on the computer. A reopened stream may already hold
    /// the same id with another model: only the model that holds it closes it.
    func close() {
        if host?.terminals[id] === self { host?.closeStream(id) }
        end("closed")
    }

    // MARK: Private

    private func deliver(_ action: TerminalAction) {
        guard sinkOwner != nil, let sink else {
            if action == .reset { backlog.removeAll() }
            backlog.append(action)
            return
        }
        sink(action)
    }

    private func flushBacklog() {
        guard sinkOwner != nil, let sink else { return }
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
            store.apply(
                event.turns ?? [],
                first: event.first ?? store.first,
                agentState: event.agentState,
                statePresent: event.agentStatePresent
            )
        case "chat_end":
            end(event.reason ?? "closed")
        default:
            break
        }
    }

    func end(_ reason: String) {
        store.end(reason)
    }

    var canSubmit: Bool {
        store.canSubmit(whileWorking: host?.chatSubmitsWhileWorking == true)
    }

    /// Typed into the agent. Enter only with `submit`, bound to the state shown.
    func send(_ text: String, submit: Bool) async throws {
        guard host?.canControl == true else {
            throw PolicyError.refused("Full control is not allowed by policy now.")
        }
        guard let clean = ChatText.clean(text), let state = store.agentState else {
            throw RPCError.refused("stale")
        }
        if submit, !canSubmit { throw RPCError.refused("stale") }
        _ = try await host?.termCall(.chatSend(chat: id, text: clean, submit: submit, state: state))
    }

    func close() {
        if host?.chats[id] === self { host?.closeStream(id) }
        end("closed")
    }
}
