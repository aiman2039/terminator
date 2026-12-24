import Foundation

enum RPCError: Error, Equatable {
    /// `{"ok":false,"error":code}` from the daemon.
    case refused(String)
    /// `{"ok":false,"error":code,"message":text}` from the daemon.
    case refusedMessage(code: String, message: String)
    case timeout
    case closed

    /// The computer's error code, when it refused.
    var code: String? {
        switch self {
        case let .refused(code), let .refusedMessage(code, _): return code
        case .timeout, .closed: return nil
        }
    }
}

/// Where unsolicited daemon messages go.
struct RPCHandlers: Sendable {
    /// `notices`. `capabilities` is nil when the computer sent none (an older daemon).
    var notices: @Sendable ([Notice], [String]?) async -> Void
    /// Terminal and chat events (`term_size`, `chat_turns`, …).
    var event: @Sendable (TermMessage) async -> Void = { _ in }
    /// 0x01 terminal output.
    var output: @Sendable (TermOutputFrame) async -> Void = { _ in }
}

private final class RequestIdGenerator: @unchecked Sendable {
    private let lock = NSLock()
    private var next: Int = 1

    func nextId() -> Int {
        lock.withLock {
            let id = next
            next += 1
            return id
        }
    }
}

/// Request ids and responses over one open `SecureChannel`.
actor RPCChannel {
    static let timeout: Duration = .seconds(15)
    /// One counter for the app, so ids stay growing across reconnects.
    private static let requestIds = RequestIdGenerator()

    private let channel: SecureChannel
    private var pending: [Int: CheckedContinuation<(IncomingMessage, Data), Error>] = [:]
    /// Review calls that can be canceled together when policy changes.
    private var reviewRequests: Set<Int> = []
    private var closed = false

    /// Frames leave in the order the actor accepted them.
    private enum Outbound {
        case request(id: Int, data: Data)
        case binary(data: Data, continuation: CheckedContinuation<Void, Error>)
    }
    private var outbound: [Outbound] = []
    private var draining = false
    private var sendExpired = false
    private var sendToken = 0
    /// The session ended because a request timed out, not a channel failure.
    private var timedOut = false

    init(_ channel: SecureChannel) {
        self.channel = channel
    }

    /// Reserves a request id before a call starts, so a late event can be
    /// matched to this request.
    func reserveId() -> Int {
        Self.requestIds.nextId()
    }

    /// Sends one request and waits for its response; `ok:false` throws `refused`.
    /// `closeOnTimeout` is false for heartbeats, so one late answer does not
    /// end a healthy session.
    func call(
        _ request: AppRequest,
        timeout: Duration = RPCChannel.timeout,
        closeOnTimeout: Bool = true
    ) async throws -> IncomingMessage {
        try await exchange(
            timeout: timeout,
            closeOnTimeout: closeOnTimeout,
            cancellable: request.isReview
        ) { try request.json(id: $0) }.message
    }

    /// The full request of one prompt. Decoded apart from `IncomingMessage`,
    /// so a bad answer fails this call and not the session.
    func permissionDetails(notice: String, eventSeq: UInt64) async throws -> PromptDetails {
        let request = AppRequest.permissionDetails(notice: notice, eventSeq: eventSeq)
        let result = try await exchange { try request.json(id: $0) }
        return try Self.decodeDetails(result.raw)
    }

    nonisolated static func decodeDetails(_ raw: Data) throws -> PromptDetails {
        struct Reply: Decodable { let details: PromptDetails }
        guard let reply = try? JSONDecoder().decode(Reply.self, from: raw) else {
            throw RPCError.refused("details")
        }
        return reply.details
    }

    /// Signs what the permission screen showed, with this Noise session.
    func signShownPermission(signer: DeviceSigner, shown: ShownPrompt) async throws -> PromptApproval {
        guard !closed else { throw RPCError.closed }
        return try await channel.signShownPermission(signer: signer, shown: shown)
    }

    /// A terminal or chat request; returns its terminal fields.
    func call(term request: TermRequest, closeOnTimeout: Bool = true) async throws -> TermMessage {
        let result = try await exchange(closeOnTimeout: closeOnTimeout) { id in
            var object = request.object()
            object["id"] = id
            return try JSONSerialization.data(withJSONObject: object, options: [.sortedKeys])
        }
        return try TermMessage.decode(result.raw)
    }

    /// A terminal or chat request with a previously reserved id.
    func call(term request: TermRequest, id: Int) async throws -> TermMessage {
        let result = try await exchange(id: id) { id in
            var object = request.object()
            object["id"] = id
            return try JSONSerialization.data(withJSONObject: object, options: [.sortedKeys])
        }
        return try TermMessage.decode(result.raw)
    }

    /// A Swarm board request (`remote-swarm-v1`).
    func call(swarm request: SwarmRequest) async throws -> SwarmReply {
        let result = try await exchange { id in
            var object = request.object()
            object["id"] = id
            return try JSONSerialization.data(withJSONObject: object, options: [.sortedKeys])
        }
        return try SwarmReply.decode(result.raw)
    }

    /// Sends a request without waiting for its answer (acks).
    func post(term request: TermRequest) async {
        guard !closed else { return }
        let id = reserveId()
        var object = request.object()
        object["id"] = id
        guard let body = try? JSONSerialization.data(withJSONObject: object, options: [.sortedKeys]) else { return }
        enqueue(.request(id: id, data: body))
    }

    /// Sends a binary plaintext (0x02 typed keys).
    func send(binary: Data) async throws {
        guard !closed else { throw RPCError.closed }
        try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, Error>) in
            enqueue(.binary(data: binary, continuation: continuation))
        }
    }

    private func exchange(
        id reservedId: Int? = nil,
        timeout: Duration = RPCChannel.timeout,
        closeOnTimeout: Bool = true,
        cancellable: Bool = false,
        _ body: (Int) throws -> Data
    ) async throws -> (id: Int, message: IncomingMessage, raw: Data) {
        guard !closed else { throw RPCError.closed }
        let id = reservedId ?? reserveId()
        let data = try body(id)
        let reply: (IncomingMessage, Data)
        if cancellable {
            reply = try await withTaskCancellationHandler {
                try await waitForReply(
                    id, data: data, timeout: timeout, closeOnTimeout: closeOnTimeout, review: true
                )
            } onCancel: {
                Task { await self.cancelPending(id) }
            }
        } else {
            reply = try await waitForReply(id, data: data, timeout: timeout, closeOnTimeout: closeOnTimeout)
        }
        if reply.0.ok == false {
            let code = reply.0.error ?? "unknown"
            if let message = reply.0.message, !message.isEmpty {
                throw RPCError.refusedMessage(code: code, message: message)
            }
            throw RPCError.refused(code)
        }
        return (id, reply.0, reply.1)
    }

    private func enqueue(_ item: Outbound) {
        guard !closed else {
            if case let .binary(_, continuation) = item {
                continuation.resume(throwing: RPCError.closed)
            }
            return
        }
        outbound.append(item)
        if !draining {
            draining = true
            Task { await self.drainOutbound() }
        }
    }

    private func drainOutbound() async {
        while !closed, !outbound.isEmpty {
            let item = outbound.removeFirst()
            switch item {
            case let .request(id, data):
                do {
                    try await sendFrame(data)
                } catch {
                    finish(id, .failure(error))
                }
            case let .binary(data, continuation):
                do {
                    try await sendFrame(data)
                    continuation.resume()
                } catch {
                    continuation.resume(throwing: error)
                }
            }
        }
        draining = false
    }

    /// A write that hangs for the request timeout closes the session.
    private func sendFrame(_ data: Data) async throws {
        sendToken &+= 1
        let token = sendToken
        sendExpired = false
        let timer = Task { [weak self] in
            try? await Task.sleep(for: Self.timeout)
            guard !Task.isCancelled else { return }
            await self?.expireSend(token)
        }
        defer {
            timer.cancel()
            if sendToken == token { sendToken &+= 1 }
        }
        do {
            try await channel.send(data)
        } catch {
            if sendExpired { throw RPCError.timeout }
            throw error
        }
    }

    private func expireSend(_ token: Int) {
        guard token == sendToken else { return }
        sendExpired = true
        timedOut = true
        shutdown()
    }

    /// Reads until the channel fails.
    func run(onNotices: @escaping @Sendable ([Notice], [String]?) async -> Void) async throws {
        try await run(RPCHandlers(notices: onNotices))
    }

    /// Reads until the channel fails. JSON goes to responses and events,
    /// 0x01 frames to `output`; anything else is dropped.
    func run(_ handlers: RPCHandlers) async throws {
        do {
            while true {
                let plain = try await channel.receive()
                switch PlainKind.of(plain) {
                case .json:
                    try await route(plain, handlers)
                case .output:
                    if let frame = try? TermOutputFrame.decode(plain) { await handlers.output(frame) }
                case .input, .unknown:
                    continue
                }
            }
        } catch {
            let failure = Self.terminalError(error, timedOut: timedOut)
            shutdown()
            throw failure
        }
    }

    /// A relay or channel error (`revoked`, `replaced`, `relay`, …) always
    /// stays as it is. Only a session closed by a timed-out request becomes
    /// `RPCError.timeout`, so the mapping does not depend on task timing.
    nonisolated static func terminalError(_ error: Error, timedOut: Bool) -> Error {
        guard timedOut else { return error }
        if error is ChannelError { return error }
        return RPCError.timeout
    }

    private func route(_ plain: Data, _ handlers: RPCHandlers) async throws {
        let message = try IncomingMessage.decode(plain)
        if let id = message.id {
            finish(id, .success((message, plain)))
        } else if message.op == "notices", let items = message.items {
            await handlers.notices(items, message.capabilities)
        } else if let op = message.op, TermMessage.eventOps.contains(op), let event = try? TermMessage.decode(plain) {
            await handlers.event(event)
        }
    }

    /// Closes the session after a heartbeat timeout. `run` sees `timedOut`
    /// before the socket closes, so a real timeout maps deterministically.
    func shutdownAfterTimeout() {
        timedOut = true
        shutdown()
    }

    func shutdown() {
        closed = true
        let waiting = pending
        pending.removeAll()
        reviewRequests.removeAll()
        waiting.values.forEach { $0.resume(throwing: RPCError.closed) }
        let queued = outbound
        outbound.removeAll()
        for item in queued {
            if case let .binary(_, continuation) = item {
                continuation.resume(throwing: RPCError.closed)
            }
        }
        channel.close()
    }

    private func waitForReply(
        _ id: Int,
        data: Data,
        timeout: Duration,
        closeOnTimeout: Bool,
        review: Bool = false
    ) async throws -> (IncomingMessage, Data) {
        try await withCheckedThrowingContinuation { continuation in
            if review { reviewRequests.insert(id) }
            pending[id] = continuation
            enqueue(.request(id: id, data: data))
            Task {
                try? await Task.sleep(for: timeout)
                self.expire(id, closeOnTimeout: closeOnTimeout)
            }
        }
    }

    private func finish(_ id: Int, _ result: Result<(IncomingMessage, Data), Error>) {
        reviewRequests.remove(id)
        pending.removeValue(forKey: id)?.resume(with: result)
    }

    /// Cancels all in-flight review calls and sends cancel frames.
    func cancelReviewRequests() {
        for id in Array(reviewRequests) {
            cancelPending(id)
        }
    }

    /// A canceled review Task stops waiting and asks the computer to cancel
    /// the queued or running job. The cancel frame has no pending waiter;
    /// its response is ignored. Only review calls pass `cancellable`.
    private func cancelPending(_ id: Int) {
        reviewRequests.remove(id)
        guard let waiting = pending.removeValue(forKey: id) else { return }
        waiting.resume(throwing: CancellationError())
        guard !closed else { return }
        let cancelId = Self.requestIds.nextId()
        let object: [String: Any] = ["id": cancelId, "op": "review_cancel", "request": id]
        guard let data = try? JSONSerialization.data(withJSONObject: object, options: [.sortedKeys]) else { return }
        enqueue(.request(id: cancelId, data: data))
    }

    /// A request that did not answer in time means the session is dead:
    /// close it so the connect loop opens a new Noise session. Heartbeats
    /// pass `closeOnTimeout: false` and count misses themselves.
    private func expire(_ id: Int, closeOnTimeout: Bool) {
        reviewRequests.remove(id)
        guard let waiting = pending.removeValue(forKey: id) else { return }
        if closeOnTimeout { timedOut = true }
        waiting.resume(throwing: RPCError.timeout)
        if closeOnTimeout { shutdown() }
    }
}
