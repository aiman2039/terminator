import Foundation

enum RPCError: Error, Equatable {
    /// `{"ok":false,"error":code}` from the daemon.
    case refused(String)
    case timeout
    case closed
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

/// Request ids and responses over one open `SecureChannel`.
actor RPCChannel {
    static let timeout: Duration = .seconds(15)

    private let channel: SecureChannel
    private var nextId = 1
    private var pending: [Int: CheckedContinuation<(IncomingMessage, Data), Error>] = [:]
    private var closed = false

    init(_ channel: SecureChannel) {
        self.channel = channel
    }

    /// Sends one request and waits for its response; `ok:false` throws `refused`.
    func call(_ request: AppRequest) async throws -> IncomingMessage {
        try await exchange { try request.json(id: $0) }.0
    }

    /// A terminal or chat request; returns its terminal fields.
    func call(term request: TermRequest) async throws -> TermMessage {
        let raw = try await exchange { id in
            var object = request.object()
            object["id"] = id
            return try JSONSerialization.data(withJSONObject: object, options: [.sortedKeys])
        }.1
        return try TermMessage.decode(raw)
    }

    /// Sends a request without waiting for its answer (acks).
    func post(term request: TermRequest) async {
        guard !closed else { return }
        let id = nextId
        nextId += 1
        var object = request.object()
        object["id"] = id
        guard let body = try? JSONSerialization.data(withJSONObject: object, options: [.sortedKeys]) else { return }
        try? await channel.send(body)
    }

    /// Sends a binary plaintext (0x02 typed keys).
    func send(binary: Data) async throws {
        guard !closed else { throw RPCError.closed }
        try await channel.send(binary)
    }

    private func exchange(_ body: (Int) throws -> Data) async throws -> (IncomingMessage, Data) {
        guard !closed else { throw RPCError.closed }
        let id = nextId
        nextId += 1
        let data = try body(id)
        let reply: (IncomingMessage, Data) = try await withCheckedThrowingContinuation { continuation in
            pending[id] = continuation
            Task { await self.transmit(data, id: id) }
            Task {
                try? await Task.sleep(for: Self.timeout)
                self.expire(id)
            }
        }
        if reply.0.ok == false { throw RPCError.refused(reply.0.error ?? "unknown") }
        return reply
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
            shutdown()
            throw error
        }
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

    func shutdown() {
        closed = true
        let waiting = pending
        pending.removeAll()
        waiting.values.forEach { $0.resume(throwing: RPCError.closed) }
        channel.close()
    }

    private func transmit(_ body: Data, id: Int) async {
        do {
            try await channel.send(body)
        } catch {
            finish(id, .failure(error))
        }
    }

    private func finish(_ id: Int, _ result: Result<(IncomingMessage, Data), Error>) {
        pending.removeValue(forKey: id)?.resume(with: result)
    }

    /// A request that did not answer in time means the session is dead:
    /// close it so the connect loop opens a new Noise session.
    private func expire(_ id: Int) {
        guard let waiting = pending.removeValue(forKey: id) else { return }
        waiting.resume(throwing: RPCError.timeout)
        shutdown()
    }
}
