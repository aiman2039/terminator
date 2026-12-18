import Combine
import Foundation

enum LinkStatus: Equatable {
    case idle
    case connecting
    case waitingForComputer
    case online
    case offline(String)
    /// Face ID was cancelled; reconnect waits for the user.
    case locked
}

/// One paired computer: its live connection, notices and terminal streams.
/// The app keeps one per computer (`HostsModel`).
@MainActor
final class HostClient: ObservableObject, Identifiable {
    @Published private(set) var pairing: Pairing
    @Published private(set) var status: LinkStatus = .idle
    @Published private(set) var notices: [Notice] = []
    /// Capabilities the computer sent with its notices.
    @Published private(set) var capabilities: Set<String> = []
    /// `hosts_info`: projects and sessions (terminal access only).
    @Published var hostsInfo: HostsInfo?
    /// The relay refused with `rate_limited` while streams were open.
    @Published var relayOutdated = false
    /// A session made by `term_create`, to open next.
    @Published var createdSession: String?
    /// Why `term_create` failed, as the computer reported it.
    @Published var createdError: String?

    nonisolated let id: String
    private let engine: RelayEngine
    private let store: HostStore
    private let unlock = DeviceUnlock()
    private var runTask: Task<Void, Never>?
    private var runGeneration = 0
    private(set) var rpc: RPCChannel?
    /// `h` of the open Noise session; terminal opens sign over it.
    private(set) var handshakeHash: Data?
    var openCounter = OpenCounter()
    var terminals: [UInt32: TerminalModel] = [:]
    var chats: [UInt32: ChatModel] = [:]
    private var pushToken: String?
    private var pushTokenSent = false

    init(pairing: Pairing, engine: RelayEngine, store: HostStore) {
        self.pairing = pairing
        id = pairing.roomId
        self.engine = engine
        self.store = store
    }

    var name: String { pairing.computerName }

    // MARK: Connection

    /// Starts the connect loop (one Face ID per foreground session).
    func connect() {
        guard pairing.blocked == nil, runTask == nil else { return }
        runGeneration += 1
        let generation = runGeneration
        runTask = Task {
            await runLoop()
            if generation == runGeneration { runTask = nil }
        }
    }

    /// Called when the app leaves the foreground.
    func disconnect() {
        runTask?.cancel()
        runTask = nil
        let current = rpc
        rpc = nil
        handshakeHash = nil
        Task { await current?.shutdown() }
        unlock.lock()
        status = .idle
    }

    private func runLoop() async {
        let decision = await ConnectLoop.run(
            attempt: { online in
                guard pairing.blocked == nil else { throw CancellationError() }
                status = .connecting
                defer {
                    rpc = nil
                    handshakeHash = nil
                    pushTokenSent = false
                }
                try await session(pairing, online: online)
            },
            report: { decision in
                switch decision {
                case let .retry(text), let .stop(text):
                    status = .offline(text)
                    // An older relay allows 60 data frames per 10 s: too few for a terminal.
                    if text == RemoteError.rateLimitedText, !terminals.isEmpty { relayOutdated = true }
                case .locked: status = .locked
                case .block: status = .idle
                }
            },
            sleep: { try await Task.sleep(for: .seconds($0)) }
        )
        if case let .block(reason) = decision { block(reason) }
    }

    /// Stops for good: the pairing keeps the block until Forget pairing.
    private func block(_ reason: PairingBlock) {
        pairing.blocked = reason
        try? store.block(pairing)
        notices = []
        endStreams("revoked")
        unlock.lock()
    }

    private func session(_ pairing: Pairing, online: () -> Void) async throws {
        // The room id is the start of the pinned fingerprint; anything else is a key change.
        guard PairingLink.roomMatches(pairing.roomId, fingerprint: pairing.daemonFingerprint) else {
            throw RelayEngineError.wrongDaemon
        }
        let key = try await unlock.key(blob: pairing.keyBlob, reason: "Connect to \(name)")
        let channel = SecureChannel(
            socketURL: pairing.socketURL,
            roomId: pairing.roomId,
            session: try engine.makeSession(roomId: pairing.roomId, daemonFingerprint: pairing.daemonFingerprint)
        )
        let hash = try await withTaskCancellationHandler {
            try await channel.open(role: .device, signer: key, pairing: nil) { [weak self] in
                await self?.setStatus(.waitingForComputer)
            }
        } onCancel: {
            channel.close()
        }
        let rpc = RPCChannel(channel)
        self.rpc = rpc
        handshakeHash = hash
        openCounter = OpenCounter()
        status = .online
        online()
        Task {
            await refresh()
            await sendPushTokenIfNeeded()
            await resumeStreams()
        }
        try await withTaskCancellationHandler {
            try await rpc.run(handlers())
        } onCancel: {
            Task { await rpc.shutdown() }
        }
    }

    private func handlers() -> RPCHandlers {
        RPCHandlers(
            notices: { [weak self] items, capabilities in await self?.setNotices(items, capabilities: capabilities) },
            event: { [weak self] event in await self?.route(event) },
            output: { [weak self] frame in await self?.route(frame) }
        )
    }

    private func setStatus(_ value: LinkStatus) {
        status = value
    }

    private func setNotices(_ items: [Notice], capabilities: [String]?) {
        notices = items
        self.capabilities = Set(capabilities ?? [])
    }

    // MARK: Operations

    func refresh() async {
        guard let rpc, let reply = try? await rpc.call(.list), let items = reply.items else { return }
        setNotices(items, capabilities: reply.capabilities)
    }

    /// The computer offers Allow once / Deny for this notice now.
    func canAnswer(_ notice: Notice) -> Bool {
        PermissionGate.offers(notice, capabilities: capabilities)
    }

    /// Face ID, then Allow once or Deny. Throws `RPCError.refused("stale")`
    /// when the request closed on the computer; nothing was sent then.
    func answer(_ notice: Notice, _ choice: PermissionChoice) async throws {
        guard canAnswer(notice), let request = choice.request(for: notice) else {
            throw RPCError.refused("stale")
        }
        try await PermissionAuth.confirm(choice)
        defer { Task { await refresh() } }
        _ = try await call(request)
    }

    func peek(_ notice: Notice) async throws -> String {
        try await call(.peek(notice: notice.id)).screen ?? ""
    }

    /// Typed on the computer without Enter.
    func reply(_ notice: Notice, text: String) async throws {
        _ = try await call(.reply(notice: notice.id, state: notice.state, text: ReplyText.sanitize(text)))
        await refresh()
    }

    func dismiss(_ notice: Notice) async throws {
        _ = try await call(.dismiss(notice: notice.id))
        notices.removeAll { $0.id == notice.id }
    }

    func snooze(_ notice: Notice) async throws {
        _ = try await call(.snooze(notice: notice.id, minutes: 15))
        notices.removeAll { $0.id == notice.id }
    }

    func call(_ request: AppRequest) async throws -> IncomingMessage {
        guard let rpc else { throw RPCError.closed }
        return try await rpc.call(request)
    }

    // MARK: Push

    /// Hex APNs token, or "" to stop pushes.
    func setPushToken(_ token: String) {
        pushToken = token
        pushTokenSent = false
        Task { await sendPushTokenIfNeeded() }
    }

    private func sendPushTokenIfNeeded() async {
        guard let token = pushToken, !pushTokenSent, let rpc else { return }
        if (try? await rpc.call(.apns(token: token))) != nil { pushTokenSent = true }
    }

    /// Deletes this pairing on this iPhone. Revoke it on the computer too.
    func forget() {
        disconnect()
        endStreams("closed")
        store.forget(pairing.roomId)
        notices = []
    }
}
