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

    /// Refreshes `hosts_info`. The old data stays visible while this runs and
    /// when it fails; a failure is thrown so the view can show a retry banner.
    /// Concurrent callers share the one in-flight result instead of returning
    /// early while it is still loading.
    func loadHosts() async throws {
        try await loadHosts { [self] in
            guard let info = try await termCall(.hostsInfo).hosts else {
                throw RPCError.refused("invalid")
            }
            return info
        }
    }

    /// Shared in-flight load, with an injectable fetch for tests.
    func loadHosts(_ fetch: @escaping @MainActor () async throws -> HostsInfo) async throws {
        if let task = hostsLoadTask {
            _ = try await task.value
            return
        }
        isLoadingHosts = true
        let task = Task { @MainActor [weak self] in
            let info = try await fetch()
            if let self { self.hostsInfo = info }
            return info
        }
        hostsLoadTask = task
        defer {
            hostsLoadTask = nil
            isLoadingHosts = false
        }
        _ = try await task.value
    }

    /// Face ID, then `term_open`. `take` takes control from another iPhone.
    func openTerminal(
        _ session: SessionInfo,
        control: Bool,
        take: Bool = false,
        stage: (@MainActor (LoadStage) -> Void)? = nil
    ) async throws -> TerminalModel {
        let controls = control && !session.viewOnly
        let mode = controls ? "control" : "view"
        let (auth, ctr) = try await signOpen(kind: "term", session: session.id, mode: mode, stage: stage)
        let reply = try await termCall(.termOpen(session: session.id, mode: mode, take: take, auth: auth, openCtr: ctr))
        guard let opened = reply.opened else { throw RPCError.refused("invalid") }
        let model = TerminalModel(
            host: self,
            session: session,
            opened: opened,
            reflow: controls && terminalReflow
        )
        terminals[opened.stream] = model
        // Confirm that the open response arrived; a lost response must not
        // leave a parked stream on the computer.
        post(.ack(stream: opened.stream, off: 0))
        return model
    }

    /// Face ID, then `chat_open`.
    func openChat(
        _ session: SessionInfo,
        stage: (@MainActor (LoadStage) -> Void)? = nil
    ) async throws -> ChatModel {
        let (auth, ctr) = try await signOpen(kind: "chat", session: session.id, mode: "view", stage: stage)
        let reply = try await termCall(.chatOpen(session: session.id, auth: auth, openCtr: ctr))
        guard let opened = reply.opened else { throw RPCError.refused("invalid") }
        let model = ChatModel(host: self, session: session, opened: opened)
        chats[opened.stream] = model
        post(.ack(stream: opened.stream, off: 0))
        return model
    }

    /// A new local shell; the computer answers later with `term_created`.
    func createTerminal(project: String) async throws {
        guard !createPending else { throw RPCError.refused("limit") }
        createdSession = nil
        createdError = nil
        createRequest = nil
        createPending = true
        createTimeout?.cancel()
        createTimeout = Task { [weak self] in
            try? await Task.sleep(for: .seconds(20))
            guard !Task.isCancelled else { return }
            self?.createTimedOut()
        }
        do {
            guard let current = rpc else { throw RPCError.closed }
            await awaitOutbound()
            guard self.rpc === current else { throw RPCError.closed }
            let id = await current.reserveId()
            guard self.rpc === current else { throw RPCError.closed }
            createRequest = id
            _ = try await current.call(term: .create(project: project), id: id)
        } catch {
            createPending = false
            createRequest = nil
            createTimeout?.cancel()
            createTimeout = nil
            throw error
        }
    }

    private func createTimedOut() {
        guard createPending else { return }
        createPending = false
        createRequest = nil
        createTimeout = nil
        if createdSession == nil && createdError == nil {
            createdError = RemoteErrorText.text("timeout")
        }
    }

    /// Called after the new session is in `hostsInfo` and opened on screen.
    func finishCreate() {
        createPending = false
        createRequest = nil
        createTimeout?.cancel()
        createTimeout = nil
    }

    func termCall(_ request: TermRequest) async throws -> TermMessage {
        guard let current = rpc else { throw RPCError.closed }
        await awaitOutbound()
        guard self.rpc === current else { throw RPCError.closed }
        return try await current.call(term: request)
    }

    func post(_ request: TermRequest) {
        enqueueOutbound { rpc in await rpc.post(term: request) }
    }

    func send(binary: Data) {
        enqueueOutbound { rpc in try? await rpc.send(binary: binary) }
    }

    /// A fresh Face ID signature bound to this Noise session and a new counter.
    func signOpen(
        kind: String,
        session: String,
        mode: String,
        reason: String? = nil,
        stage: (@MainActor (LoadStage) -> Void)? = nil
    ) async throws -> (String, UInt64) {
        stage?(.faceID)
        let prompt = reason ?? "Open a terminal on \(name)"
        let key = try await DeviceKey.freshKey(blob: pairing.keyBlob, reason: prompt)
        guard rpc != nil, let hash = handshakeHash else { throw RPCError.closed }
        stage?(.connecting)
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
            guard createPending, let request = event.request, request == createRequest else { return }
            createRequest = nil
            if let session = event.session {
                createdSession = session
                createdError = nil
                Task { try? await loadHosts() }
            } else {
                createPending = false
                createTimeout?.cancel()
                createTimeout = nil
                createdError = event.error ?? "The computer could not create a terminal."
            }
        default:
            break
        }
    }

    /// After a reconnect: `resume` every open stream (no Face ID).
    /// Only a `not_found` answer ends a stream; a transport failure keeps it
    /// for the next connection.
    func resumeStreams(rpc target: RPCChannel? = nil) async {
        guard let target = target ?? rpc, self.rpc === target else { return }
        for (stream, model) in terminals {
            guard self.rpc === target, !Task.isCancelled else { return }
            guard terminals[stream] === model else { continue }
            let request = TermRequest.resume(stream: stream, resume: model.state.resume, lastOff: model.state.resumeOffset)
            do {
                let reply = try await target.call(term: request)
                guard self.rpc === target else { return }
                if terminals[stream] === model, let opened = reply.opened {
                    model.resumed(opened)
                }
            } catch let RPCError.refused(code) {
                guard self.rpc === target else { return }
                guard terminals[stream] === model else { continue }
                model.end(code == "forbidden" ? "scope" : "gone")
                terminals[stream] = nil
            } catch {
                return
            }
        }
        for (chat, model) in chats {
            guard self.rpc === target, !Task.isCancelled else { return }
            guard chats[chat] === model else { continue }
            do {
                _ = try await target.call(term: .resume(stream: chat, resume: model.resume, lastOff: 0))
                guard self.rpc === target else { return }
            } catch let RPCError.refused(code) {
                guard self.rpc === target else { return }
                guard chats[chat] === model else { continue }
                model.end(code == "forbidden" ? "scope" : "gone")
                chats[chat] = nil
            } catch {
                return
            }
        }
    }

    func closeStream(_ stream: UInt32) {
        forgetStream(stream)
        pendingCloses.insert(stream)
        Task { [weak self] in await self?.flushPendingCloses() }
    }

    /// Sends queued stream closes in order; keeps a close for the next session
    /// when the connection is not ready.
    func flushPendingCloses(rpc target: RPCChannel? = nil) async {
        guard let target = target ?? rpc, self.rpc === target else { return }
        await awaitOutbound()
        while let stream = pendingCloses.first {
            guard self.rpc === target else { return }
            do {
                _ = try await target.call(term: .close(stream: stream))
                pendingCloses.remove(stream)
            } catch RPCError.refused {
                pendingCloses.remove(stream)
            } catch {
                return
            }
        }
    }

    func endStreams(_ reason: String) {
        terminals.values.forEach { $0.end(reason) }
        chats.values.forEach { $0.end(reason) }
        terminals = [:]
        chats = [:]
        pendingCloses.removeAll()
    }

    func forgetStream(_ stream: UInt32) {
        terminals[stream] = nil
        chats[stream] = nil
    }
}
