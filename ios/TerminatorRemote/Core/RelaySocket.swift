import Foundation

enum SocketMessage: Equatable {
    case text(String)
    case binary(Data)
}

/// Refuses HTTP redirects: a relay must answer the exact `wss://` URL from
/// the pairing QR code, never redirect to another host or scheme.
final class RedirectBlocker: NSObject, URLSessionTaskDelegate, @unchecked Sendable {
    func urlSession(
        _ session: URLSession,
        task: URLSessionTask,
        willPerformHTTPRedirection response: HTTPURLResponse,
        newRequest request: URLRequest,
        completionHandler: @escaping (URLRequest?) -> Void
    ) {
        completionHandler(nil)
    }
}

/// One WebSocket to the relay. Sends a "ping" text every 30 s; the relay answers
/// "pong" by auto-response, which is dropped here.
/// The session is ephemeral (no cookies, cache or credential storage) and
/// does not follow HTTP redirects. `URLSessionWebSocketTask` is thread safe;
/// the lock guards `heartbeatTask`.
final class RelaySocket: @unchecked Sendable {
    static let heartbeat: Duration = .seconds(30)

    private let task: URLSessionWebSocketTask
    private let session: URLSession
    private let blocker: RedirectBlocker
    private let lock = NSLock()
    private var heartbeatTask: Task<Void, Never>?

    /// Ephemeral, cookie-free, cache-free TLS >= 1.2 configuration.
    static func configuration() -> URLSessionConfiguration {
        let config = URLSessionConfiguration.ephemeral
        config.httpCookieStorage = nil
        config.urlCredentialStorage = nil
        config.urlCache = nil
        config.httpShouldSetCookies = false
        config.httpCookieAcceptPolicy = .never
        config.requestCachePolicy = .reloadIgnoringLocalAndRemoteCacheData
        config.tlsMinimumSupportedProtocolVersion = .TLSv12
        return config
    }

    init(url: URL, session: URLSession? = nil) {
        if let session {
            self.session = session
            blocker = RedirectBlocker()
            task = session.webSocketTask(with: url)
        } else {
            let blocker = RedirectBlocker()
            let session = URLSession(
                configuration: Self.configuration(),
                delegate: blocker,
                delegateQueue: nil
            )
            self.blocker = blocker
            self.session = session
            task = session.webSocketTask(with: url)
        }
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
        session.finishTasksAndInvalidate()
    }

    deinit {
        lock.withLock { heartbeatTask?.cancel() }
        task.cancel(with: .goingAway, reason: nil)
        session.invalidateAndCancel()
    }
}
