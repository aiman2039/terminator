import Foundation

enum SocketMessage: Equatable {
    case text(String)
    case binary(Data)
}

/// One WebSocket to the relay. Sends a "ping" text every 30 s; the relay answers
/// "pong" by auto-response, which is dropped here.
/// `URLSessionWebSocketTask` is thread safe; the lock guards `heartbeatTask`.
final class RelaySocket: @unchecked Sendable {
    static let heartbeat: Duration = .seconds(30)

    private let task: URLSessionWebSocketTask
    private let lock = NSLock()
    private var heartbeatTask: Task<Void, Never>?

    init(url: URL, session: URLSession = .shared) {
        task = session.webSocketTask(with: url)
        task.maximumMessageSize = DataFrame.maxFrame
    }

    func resume() {
        task.resume()
        let task = task
        let beat = Task {
            while !Task.isCancelled {
                try? await Task.sleep(for: Self.heartbeat)
                try? await task.send(.string("ping"))
            }
        }
        lock.withLock { heartbeatTask = beat }
    }

    func send(text: String) async throws {
        try await task.send(.string(text))
    }

    func send(binary: Data) async throws {
        try await task.send(.data(binary))
    }

    func receive() async throws -> SocketMessage {
        while true {
            let message: URLSessionWebSocketTask.Message
            do {
                message = try await task.receive()
            } catch {
                if let closed = ChannelError.closed(code: task.closeCode.rawValue, reason: task.closeReason) {
                    throw closed
                }
                throw error
            }
            switch message {
            case let .string(text):
                if text == "pong" { continue }
                return .text(text)
            case let .data(data):
                return .binary(data)
            @unknown default:
                continue
            }
        }
    }

    func close() {
        lock.withLock { heartbeatTask?.cancel() }
        task.cancel(with: .goingAway, reason: nil)
    }

    deinit {
        close()
    }
}
