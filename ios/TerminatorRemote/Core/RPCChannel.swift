import Foundation

enum RPCError: Error, Equatable {
    /// `{"ok":false,"error":code}` from the daemon.
    case refused(String)
    case timeout
    case closed
}

/// Request ids and responses over one open `SecureChannel`.
actor RPCChannel {
    static let timeout: Duration = .seconds(15)

    private let channel: SecureChannel
    private var nextId = 1
    private var pending: [Int: CheckedContinuation<IncomingMessage, Error>] = [:]
    private var closed = false

    init(_ channel: SecureChannel) {
        self.channel = channel
    }

    /// Sends one request and waits for its response; `ok:false` throws `refused`.
    func call(_ request: AppRequest) async throws -> IncomingMessage {
        guard !closed else { throw RPCError.closed }
        let id = nextId
        nextId += 1
        let body = try request.json(id: id)
        let reply: IncomingMessage = try await withCheckedThrowingContinuation { continuation in
            pending[id] = continuation
            Task { await self.transmit(body, id: id) }
            Task {
                try? await Task.sleep(for: Self.timeout)
                self.finish(id, .failure(RPCError.timeout))
            }
        }
        if reply.ok == false { throw RPCError.refused(reply.error ?? "unknown") }
        return reply
    }

    /// Reads until the channel fails. Unsolicited `notices` go to `onNotices`.
    /// `capabilities` is nil when the computer sent none (an older daemon).
    func run(onNotices: @escaping @Sendable ([Notice], [String]?) async -> Void) async throws {
        do {
            while true {
                let message = try IncomingMessage.decode(try await channel.receive())
                if let id = message.id {
                    finish(id, .success(message))
                } else if message.op == "notices", let items = message.items {
                    await onNotices(items, message.capabilities)
                }
            }
        } catch {
            shutdown()
            throw error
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

    private func finish(_ id: Int, _ result: Result<IncomingMessage, Error>) {
        pending.removeValue(forKey: id)?.resume(with: result)
    }
}
