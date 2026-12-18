import Foundation

/// Terminal and chat streams of one computer (`remote-terminal-v1`).
extension HostClient {
    /// The computer serves terminals to this iPhone (switch on, scope above Notices).
    var terminalAccess: Bool {
        capabilities.contains(TermCapability.terminal)
    }

    /// The computer restores the desktop size when the phone leaves.
    var terminalReflow: Bool {
        capabilities.contains(TermCapability.reflow)
    }

    func loadHosts() async throws {
        hostsInfo = try await termCall(.hostsInfo).hosts
    }

    /// Face ID, then `term_open`. `take` takes control from another iPhone.
    func openTerminal(_ session: SessionInfo, control: Bool, take: Bool = false) async throws -> TerminalModel {
        let controls = control && !session.viewOnly
        let mode = controls ? "control" : "view"
        let (auth, ctr) = try await signOpen(kind: "term", session: session.id, mode: mode)
        let reply = try await termCall(.termOpen(session: session.id, mode: mode, take: take, auth: auth, openCtr: ctr))
        guard let opened = reply.opened else { throw RPCError.refused("invalid") }
        let model = TerminalModel(
            host: self,
            session: session,
            opened: opened,
            reflow: controls && terminalReflow
        )
        terminals[opened.stream] = model
        return model
    }

    /// Face ID, then `chat_open`.
    func openChat(_ session: SessionInfo) async throws -> ChatModel {
        let (auth, ctr) = try await signOpen(kind: "chat", session: session.id, mode: "view")
        let reply = try await termCall(.chatOpen(session: session.id, auth: auth, openCtr: ctr))
        guard let opened = reply.opened else { throw RPCError.refused("invalid") }
        let model = ChatModel(host: self, session: session, opened: opened)
        chats[opened.stream] = model
        return model
    }

    /// A new local shell; the computer answers later with `term_created`.
    func createTerminal(project: String) async throws {
        createdSession = nil
        createdError = nil
        _ = try await termCall(.create(project: project))
    }

    func termCall(_ request: TermRequest) async throws -> TermMessage {
        guard let rpc else { throw RPCError.closed }
        return try await rpc.call(term: request)
    }

    func post(_ request: TermRequest) {
        guard let rpc else { return }
        Task { await rpc.post(term: request) }
    }

    func send(binary: Data) {
        guard let rpc else { return }
        Task { try? await rpc.send(binary: binary) }
    }

    /// A fresh Face ID signature bound to this Noise session and a new counter.
    private func signOpen(kind: String, session: String, mode: String) async throws -> (String, UInt64) {
        guard let hash = handshakeHash else { throw RPCError.closed }
        let key = try await DeviceKey.freshKey(blob: pairing.keyBlob, reason: "Open a terminal on \(name)")
        let ctr = openCounter.next()
        let message = OpenAuthMessage.bytes(
            roomId: pairing.roomId, handshakeHash: hash, kind: kind, session: session, mode: mode, openCtr: ctr
        )
        return (Base64URL.encode(try key.sign(message)), ctr)
    }

    // MARK: Routing

    func route(_ frame: TermOutputFrame) {
        terminals[frame.stream]?.receive(frame)
    }

    func route(_ event: TermMessage) {
        switch event.op {
        case "term_size", "term_mode", "term_end":
            guard let stream = event.stream, let model = terminals[stream] else { return }
            model.apply(event)
            if event.op == "term_end" { terminals[stream] = nil }
        case "chat_turns", "chat_end":
            guard let chat = event.chat, let model = chats[chat] else { return }
            model.apply(event)
            if event.op == "chat_end" { chats[chat] = nil }
        case "term_created":
            if let session = event.session {
                createdSession = session
                createdError = nil
            } else {
                createdError = event.error ?? "The computer could not create a terminal."
            }
            Task { try? await loadHosts() }
        default:
            break
        }
    }

    /// After a reconnect: `resume` every open stream (no Face ID).
    func resumeStreams() async {
        for (stream, model) in terminals {
            let request = TermRequest.resume(stream: stream, resume: model.state.resume, lastOff: model.state.resumeOffset)
            if (try? await termCall(request)) == nil { model.end("gone"); terminals[stream] = nil }
        }
        for (chat, model) in chats {
            if (try? await termCall(.resume(stream: chat, resume: model.resume, lastOff: 0))) == nil {
                model.end("gone")
                chats[chat] = nil
            }
        }
    }

    func endStreams(_ reason: String) {
        terminals.values.forEach { $0.end(reason) }
        chats.values.forEach { $0.end(reason) }
        terminals = [:]
        chats = [:]
    }

    func forgetStream(_ stream: UInt32) {
        terminals[stream] = nil
        chats[stream] = nil
    }
}
