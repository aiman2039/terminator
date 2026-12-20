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

/// Counts consecutive unanswered heartbeats. One miss is tolerated so a
/// single latency spike does not close healthy streams.
struct HeartbeatTracker: Equatable {
    static let missesBeforeClose = 2
    private(set) var misses = 0

    mutating func answered() {
        misses = 0
    }

    /// Returns true when the session should close.
    mutating func missed() -> Bool {
        misses += 1
        return misses >= Self.missesBeforeClose
    }
}

/// One paired computer: its live connection, notices and terminal streams.
/// The app keeps one per computer (`HostsModel`).
@MainActor
final class HostClient: ObservableObject, Identifiable {
    @Published private(set) var pairing: Pairing
    @Published private(set) var status: LinkStatus = .idle
    @Published private(set) var notices: [Notice] = []
    /// True after the first `notices`/`list` answer; views show loading before it.
    @Published private(set) var hasLoadedNotices = false
    /// Capabilities the computer sent with its notices.
    @Published private(set) var capabilities: Set<String> = []
    /// `hosts_info`: projects and sessions (terminal access only).
    @Published var hostsInfo: HostsInfo? {
        didSet { rebuildSessionCache() }
    }
    /// Live sessions grouped by project, rebuilt once per `hosts_info`.
    @Published private(set) var sessionsByProject: [String: [SessionInfo]] = [:]
    /// A `hosts_info` request is in flight; old data stays visible.
    @Published var isLoadingHosts = false
    /// The one in-flight `hosts_info` task shared by concurrent callers.
    var hostsLoadTask: Task<HostsInfo, Error>?
    /// Incremented when managed policy hides review; views clear cached data.
    @Published private(set) var reviewPolicyEpoch = 0
    /// Local Full control expired by managed policy; streams become view only.
    @Published var controlExpired = false
    var controlStartedAt: Date?
    var controlExpiryTask: Task<Void, Never>?
    /// The relay refused with `rate_limited` while streams were open.
    @Published var relayOutdated = false
    /// A session made by `term_create`, to open next.
    @Published var createdSession: String?
    /// Why `term_create` failed, as the computer reported it.
    @Published var createdError: String?
    /// A `term_create` request waits for its `term_created` event.
    @Published var createPending = false
    var createRequest: Int?
    /// Ask agent text for the next chat composer (never sent automatically).
    @Published var pendingComposerDraft: String?

    nonisolated let id: String
    private let engine: RelayEngine
    private let store: HostStore
    private let unlock = DeviceUnlock()
    /// One Face ID approval for project review reads, shared by file opens
    /// until the app leaves the foreground or the approval idles out.
    let reviewUnlock = DeviceUnlock()
    private var runTask: Task<Void, Never>?
    private var runGeneration = 0
    private(set) var rpc: RPCChannel?
    /// `h` of the open Noise session; terminal opens sign over it.
    private(set) var handshakeHash: Data?
    var openCounter = OpenCounter()
    var terminals: [UInt32: TerminalModel] = [:]
    var chats: [UInt32: ChatModel] = [:]
    /// Sends queued one after the other, in call order.
    var sendChain: Task<Void, Never>?
    /// Stream ids the user closed while offline; sent on the next connection.
    var pendingCloses: Set<UInt32> = []
    var createTimeout: Task<Void, Never>?
    private var pushToken: String?
    private var pushTokenSent = false
    private var pushTokenTask: Task<Void, Never>?
    /// Test hook replacing the live RPC APNs clear.
    var pushClearForTesting: (() async -> Void)?
    static let pushClearTimeout: Duration = .seconds(2)
    static let heartbeatEvery: Duration = .seconds(10)
    static let heartbeatTimeout: Duration = .seconds(8)

    init(pairing: Pairing, engine: RelayEngine, store: HostStore) {
        self.pairing = pairing
        id = pairing.roomId
        self.engine = engine
        self.store = store
    }

    var name: String { pairing.computerName }

    private func rebuildSessionCache() {
        guard let sessions = hostsInfo?.sessions else {
            sessionsByProject = [:]
            return
        }
        sessionsByProject = Dictionary(grouping: sessions.filter(\.live), by: \.project)
    }

    /// Live sessions of one project, from the cached `hosts_info` groups.
    func liveSessions(project id: String) -> [SessionInfo] {
        sessionsByProject[id] ?? []
    }

    /// An open permission prompt of one session that this iPhone may answer.
    func permissionPrompt(session id: String) -> Notice? {
        notices.first { $0.session == id && canAnswer($0) }
    }

    /// Waits briefly for the connection loop to come online (notification tap).
    func waitUntilOnline(timeout: Duration = .seconds(5)) async -> Bool {
        if status == .online { return true }
        let deadline = ContinuousClock.now + timeout
        while ContinuousClock.now < deadline {
            if status == .online { return true }
            if pairing.blocked != nil {
                return false
            }
            if case .locked = status {
                return false
            }
            try? await Task.sleep(for: .milliseconds(100))
        }
        return status == .online
    }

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

    /// Invalidates the Face ID approval without dropping the live session.
    func lockUnlock() {
        unlock.lock()
        reviewUnlock.lock()
    }

    /// Called when the app leaves the foreground.
    func disconnect() {
        runTask?.cancel()
        runTask = nil
        let current = rpc
        rpc = nil
        handshakeHash = nil
        sendChain = nil
        Task { await current?.shutdown() }
        unlock.lock()
        reviewUnlock.lock()
        status = .idle
    }

    private func runLoop() async {
        let decision = await ConnectLoop.run(
            attempt: { online in
                guard pairing.blocked == nil else { throw CancellationError() }
                status = .connecting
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
        createPending = false
        createRequest = nil
        createTimeout?.cancel()
        createTimeout = nil
        endStreams("revoked")
        unlock.lock()
        reviewUnlock.lock()
    }

    private func session(_ pairing: Pairing, online: () -> Void) async throws {
        // The room id is the start of the pinned fingerprint; anything else is a key change.
        guard PairingLink.roomMatches(pairing.roomId, fingerprint: pairing.daemonFingerprint) else {
            throw RelayEngineError.wrongDaemon
        }
        if let problem = ManagedPolicy.load().relayProblem(pairing.relayURL) {
            throw PolicyError.refused(problem)
        }
        // Make the Noise session before Face ID, so a missing protocol core
        // fails without a Face ID prompt.
        let noise = try engine.makeSession(roomId: pairing.roomId, daemonFingerprint: pairing.daemonFingerprint)
        let key = try await unlock.key(blob: pairing.keyBlob, reason: "Connect to \(name)")
        let channel = SecureChannel(
            socketURL: pairing.socketURL,
            roomId: pairing.roomId,
            session: noise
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
        self.sendChain = nil
        handshakeHash = hash
        pushTokenSent = false
        openCounter = OpenCounter()
        status = .online
        online()
        let heartbeat = Task { [weak self] in
            await self?.runHeartbeat(rpc)
        }
        defer {
            heartbeat.cancel()
            if self.rpc === rpc {
                self.rpc = nil
                self.handshakeHash = nil
                self.sendChain = nil
                self.pushTokenSent = false
            }
        }
        Task { [weak self] in
            await self?.afterOnline(rpc)
        }
        try await withTaskCancellationHandler {
            try await rpc.run(handlers())
        } onCancel: {
            Task { await rpc.shutdown() }
        }
    }

    /// Pings the computer through the Noise session. A sleeping or dead
    /// computer stops answering; two misses in a row close the session so
    /// the loop reconnects. New daemons answer a tiny `ping`; older ones get
    /// `list`, whose answer also refreshes the notices.
    private func runHeartbeat(_ rpc: RPCChannel) async {
        var tracker = HeartbeatTracker()
        var pingRefused = false
        while !Task.isCancelled {
            try? await Task.sleep(for: Self.heartbeatEvery)
            guard !Task.isCancelled, self.rpc === rpc else { return }
            let usePing = !pingRefused && capabilities.contains(Capability.relayPing)
            let request: AppRequest = usePing ? .ping : .list
            do {
                let reply = try await rpc.call(
                    request,
                    timeout: Self.heartbeatTimeout,
                    closeOnTimeout: false
                )
                guard self.rpc === rpc else { return }
                tracker.answered()
                if request == .list, let items = reply.items {
                    setNotices(items, capabilities: reply.capabilities)
                }
            } catch RPCError.refused {
                guard self.rpc === rpc else { return }
                tracker.answered()
                // A daemon that does not answer `ping` still answers `list`.
                if request == .ping { pingRefused = true }
            } catch RPCError.timeout {
                guard self.rpc === rpc else { return }
                if tracker.missed() {
                    await rpc.shutdownAfterTimeout()
                    return
                }
            } catch {
                guard self.rpc === rpc else { return }
                await rpc.shutdown()
                return
            }
        }
    }

    /// Runs once on the new session; each step stops if the session changed.
    private func afterOnline(_ rpc: RPCChannel) async {
        guard self.rpc === rpc else { return }
        await flushPendingCloses(rpc: rpc)
        guard self.rpc === rpc else { return }
        await refresh(rpc: rpc)
        guard self.rpc === rpc else { return }
        await sendPushTokenIfNeeded(rpc: rpc)
        guard self.rpc === rpc else { return }
        await resumeStreams(rpc: rpc)
    }

    /// Adds work to the ordered outbound chain. Tasks run in call order.
    func enqueueOutbound(_ work: @escaping @Sendable (RPCChannel) async -> Void) {
        guard let rpc else { return }
        let previous = sendChain
        sendChain = Task {
            await previous?.value
            await work(rpc)
        }
    }

    /// Waits until all sends queued before this call have finished.
    func awaitOutbound() async {
        let chain = sendChain
        await chain?.value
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

    func setNotices(
        _ items: [Notice], capabilities: [String]?, policy: ManagedPolicy = ManagedPolicy.load()
    ) {
        notices = items.map {
            Self.sanitizedNotice(
                $0, allowingText: policy.allowsNoticeText, allowingTerminal: policy.allowsTerminal
            )
        }
        self.capabilities = Set(capabilities ?? [])
        hasLoadedNotices = true
    }

    /// Test hook: sets connection status without opening a connection.
    func setStatusForTesting(_ value: LinkStatus) {
        setStatus(value)
    }

    /// Test hook: replaces the notice list and capabilities without a socket.
    func setNoticesForTesting(_ items: [Notice], capabilities: [String]? = nil) {
        setNotices(items, capabilities: capabilities)
    }

    /// Removes notice text, session ids and project ids already loaded in
    /// memory when managed policy turns them off.
    func clearNoticeAccessIfPolicyDenies(
        allowingTerminal terminalAllow: Bool? = nil,
        allowingText textAllow: Bool? = nil
    ) {
        let policy = ManagedPolicy.load()
        let allowTerminal = terminalAllow ?? policy.allowsTerminal
        let allowText = textAllow ?? policy.allowsNoticeText
        let stripped = notices.map {
            Self.sanitizedNotice($0, allowingText: allowText, allowingTerminal: allowTerminal)
        }
        if stripped != notices { notices = stripped }
    }

    /// Lets extensions invalidate cached review screens after a policy change.
    func noteReviewPolicyDenied() {
        reviewPolicyEpoch &+= 1
    }

    private static func sanitizedNotice(
        _ item: Notice, allowingText: Bool, allowingTerminal: Bool
    ) -> Notice {
        let keepText = allowingText || item.text == nil
        let keepTerminal = allowingTerminal || (item.session == nil && item.projectId == nil)
        guard keepText && keepTerminal else {
            return Notice(
                id: item.id, agent: item.agent, project: item.project, state: item.state,
                createdMs: item.createdMs, text: allowingText ? item.text : nil,
                permission: item.permission, session: allowingTerminal ? item.session : nil,
                projectId: allowingTerminal ? item.projectId : nil
            )
        }
        return item
    }

    // MARK: Operations

    func refresh() async {
        await refresh(rpc: rpc)
    }

    private func refresh(rpc target: RPCChannel?) async {
        guard let target, self.rpc === target else { return }
        guard let reply = try? await target.call(.list), let items = reply.items else { return }
        guard self.rpc === target else { return }
        setNotices(items, capabilities: reply.capabilities)
    }

    /// The computer offers Allow once / Deny for this notice now.
    func canAnswer(_ notice: Notice) -> Bool {
        PermissionGate.offers(notice, capabilities: capabilities)
    }

    /// Fresh Face ID key and signature, then Allow once or Deny. Throws
    /// `RPCError.refused("stale")` when the request closed on the computer;
    /// nothing was sent then.
    func answer(_ notice: Notice, _ choice: PermissionChoice) async throws {
        guard let prompt = notice.permission, currentMatches(notice) else {
            throw RPCError.refused("stale")
        }
        if choice == .allowOnce && prompt.truncated {
            throw RPCError.refused("truncated")
        }
        let key: DeviceKey
        do {
            key = try await DeviceKey.freshKey(
                blob: pairing.keyBlob,
                reason: PermissionAuth.reason(choice)
            )
        } catch {
            throw PermissionAuthError.cancelled
        }
        guard let current = rpc, self.rpc === current, let hash = handshakeHash else {
            throw RPCError.closed
        }
        // Sign the fixed prompt the user saw, and only if it is still current.
        guard currentMatches(notice) else {
            throw RPCError.refused("stale")
        }
        let message = PermissionAuthMessage.bytes(
            roomId: pairing.roomId,
            handshakeHash: hash,
            notice: notice.id,
            eventSeq: prompt.eventSeq,
            allow: choice == .allowOnce
        )
        let auth = Base64URL.encode(try key.sign(message))
        guard let request = choice.request(for: notice, auth: auth) else {
            throw RPCError.refused("stale")
        }
        defer { Task { await refresh() } }
        _ = try await call(request)
    }

    /// The live notice is still the exact permission prompt shown.
    private func currentMatches(_ notice: Notice) -> Bool {
        guard let live = notices.first(where: { $0.id == notice.id }) else { return false }
        return canAnswer(notice) && live.permission == notice.permission && canAnswer(live)
    }

    func peek(_ notice: Notice) async throws -> String {
        try await call(.peek(notice: notice.id)).screen ?? ""
    }

    /// Typed on the computer without Enter.
    func reply(_ notice: Notice, text: String) async throws {
        _ = try await call(.reply(notice: notice.id, state: notice.state, text: ReplyText.sanitize(text)))
        await refresh()
    }

    /// Removes the notice at once; restores it at its old index on error.
    func dismiss(_ notice: Notice) async throws {
        try await removeOptimistically(notice) { [self] in
            _ = try await call(.dismiss(notice: notice.id))
        }
    }

    /// Removes the notice at once; restores it at its old index on error.
    func snooze(_ notice: Notice, minutes: Int = 15) async throws {
        try await removeOptimistically(notice) { [self] in
            _ = try await call(.snooze(notice: notice.id, minutes: minutes))
        }
    }

    /// Removes the notice at once; restores it at its old index on error.
    /// The send closure lets tests drive success and failure without a socket.
    func removeOptimistically(_ notice: Notice, send: () async throws -> Void) async throws {
        let originalIndex = notices.firstIndex { $0.id == notice.id }
        if originalIndex != nil {
            notices = NoticeList.removing(notice.id, from: notices)
        }
        do {
            try await send()
        } catch {
            if let originalIndex {
                notices = NoticeList.restoring(notice, at: originalIndex, to: notices)
            }
            throw error
        }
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
        pushTokenTask?.cancel()
        pushTokenTask = Task { await sendPushTokenIfNeeded() }
    }

    /// Waits for the queued APNs token update, best effort.
    func waitForPushToken() async {
        await pushTokenTask?.value
    }

    private func sendPushTokenIfNeeded() async {
        await sendPushTokenIfNeeded(rpc: rpc)
    }

    private func sendPushTokenIfNeeded(rpc target: RPCChannel?) async {
        guard let token = pushToken, !pushTokenSent, let target, self.rpc === target else { return }
        let clearing = token.isEmpty
        let timeout = clearing ? Self.pushClearTimeout : RPCChannel.timeout
        if (try? await target.call(
            .apns(token: token),
            timeout: timeout,
            closeOnTimeout: !clearing
        )) != nil, self.rpc === target {
            pushTokenSent = true
        }
    }

    /// Deletes this pairing on this iPhone. Before disconnecting, a live
    /// connection best-effort asks the computer to stop pushes for this device.
    func forget() async {
        if pairing.blocked == nil, status == .online {
            if let clear = pushClearForTesting {
                await clear()
            } else if let current = rpc {
                _ = try? await current.call(
                    .apns(token: ""),
                    timeout: Self.pushClearTimeout,
                    closeOnTimeout: false
                )
            }
        }
        disconnect()
        endStreams("closed")
        pendingCloses.removeAll()
        createTimeout?.cancel()
        createTimeout = nil
        createPending = false
        createRequest = nil
        createdSession = nil
        createdError = nil
        pendingComposerDraft = nil
        store.forget(pairing.roomId)
        ProjectPins(host: pairing.roomId).clear()
        notices = []
    }
}
