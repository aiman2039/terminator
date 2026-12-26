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
    @Published private(set) var customName: String?
    private var chatDrafts: [String: ChatDraft] = [:]
    @Published private(set) var status: LinkStatus = .idle
    @Published private(set) var notices: [Notice] = []
    /// Notice ids dismissed here: a stale list answer or event cannot show them again.
    private var dismissedNoticeIDs: Set<String> = []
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
    /// The app's one Face ID approval: connects, terminal and chat opens,
    /// review reads and swarm writes reuse it until the app is backgrounded.
    var unlock: DeviceUnlock { DeviceUnlock.app }
    private var runTask: Task<Void, Never>?
    private var runGeneration = 0
    private var stoppedByPolicy = false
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
        customName = store.name(pairing.roomId)
    }

    /// The user's name for this computer, else a short name from its room id.
    var name: String { customName ?? pairing.computerName }

    /// Saves the name on this iPhone only; an empty one restores the default.
    func rename(_ text: String) throws {
        let clean = ComputerName.clean(text)
        try store.setName(clean, for: id)
        customName = clean
    }

    /// The unsent chat text and reading place of one session, in memory only.
    func chatDraft(session id: String) -> ChatDraft {
        if let draft = chatDrafts[id] { return draft }
        let draft = ChatDraft()
        chatDrafts[id] = draft
        return draft
    }

    /// The session of a notice, when this iPhone may open it now (View or
    /// Full control). Only a session that the computer lists now.
    func openableSession(_ notice: Notice) -> String? {
        guard terminalAccess, let info = hostsInfo, info.canView else { return nil }
        return NoticeRules.sessionId(notice, known: Set(info.sessions.map(\.id)))
    }

    /// "Open chat", or "Open terminal" for a session known to have no chat.
    func openTitle(session id: String) -> String {
        let session = hostsInfo?.sessions.first { $0.id == id }
        return session?.chat == false ? "Open terminal" : "Open chat"
    }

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
    }

    /// Called when the app leaves the foreground.
    func disconnect() {
        // The next foreground connects again and checks the policy then.
        stoppedByPolicy = false
        dropConnection()
        unlock.lock()
        status = .idle
    }

    /// Managed policy refuses this relay now: ends every stream, closes the
    /// connection and shows why. The Face ID approval stays: other computers
    /// share it.
    func stopForPolicy(_ problem: String) {
        stoppedByPolicy = true
        endStreams("policy")
        dropConnection()
        status = .offline(problem)
    }

    /// Managed policy allows the relay again after `stopForPolicy`.
    func resumeAfterPolicy() {
        guard stoppedByPolicy else { return }
        stoppedByPolicy = false
        connect()
    }

    private func dropConnection() {
        runTask?.cancel()
        runTask = nil
        let current = rpc
        rpc = nil
        handshakeHash = nil
        sendChain = nil
        Task { await current?.shutdown() }
    }

    private func runLoop() async {
        _ = await ConnectLoop.run(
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
                }
            },
            sleep: { try await Task.sleep(for: .seconds($0)) }
        )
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
        // Disconnected (background, policy) while the handshake finished.
        try Task.checkCancellation()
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
        notices = DismissedNotices.filter(items, dismissed: dismissedNoticeIDs).map {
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

    /// The computer can send the full request of this prompt now.
    func offersDetails(_ notice: Notice) -> Bool {
        PermissionGate.offersDetails(notice, capabilities: capabilities)
    }

    /// The full request, for the open permission screen only.
    func permissionDetails(_ notice: Notice) async throws -> PromptDetails {
        guard let prompt = notice.permission else { throw RPCError.refused("stale") }
        guard let rpc else { throw RPCError.closed }
        return try await rpc.permissionDetails(notice: notice.id, eventSeq: prompt.eventSeq)
    }

    /// Fresh Face ID key and signature, then Allow once or Deny. Throws
    /// `RPCError.refused("stale")` when the request closed on the computer;
    /// nothing was sent then. `shown` is the full request on the screen: the
    /// signature covers that value, and `stillShown` is checked after Face ID.
    func answer(
        _ notice: Notice, _ choice: PermissionChoice,
        shown: PromptDetails? = nil, stillShown: () -> Bool = { true }
    ) async throws {
        guard let prompt = notice.permission, currentMatches(notice) else {
            throw RPCError.refused("stale")
        }
        let shown = choice == .allowOnce ? shown : nil
        if let shown, shown.eventSeq != prompt.eventSeq || !shown.isShowable {
            throw RPCError.refused("details")
        }
        if choice == .allowOnce && shown == nil && prompt.truncated {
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
        if let shown {
            let approval = try await current.signShownPermission(
                signer: key, shown: ShownPrompt(notice: notice.id, details: shown)
            )
            let request = try Self.allowRequest(notice, shown: shown, approval: approval)
            // The text left the screen, or the session ended, meanwhile.
            guard self.rpc === current, stillShown() else { throw RPCError.closed }
            guard currentMatches(notice) else { throw RPCError.refused("stale") }
            defer { Task { await refresh() } }
            _ = try await current.call(request)
            return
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

    /// The Allow of a shown request; refuses a signature over another text.
    nonisolated static func allowRequest(
        _ notice: Notice, shown: PromptDetails, approval: PromptApproval
    ) throws -> AppRequest {
        guard approval.details == Base64URL.encode(PermissionDetailsMessage.hash(shown)) else {
            throw RelayEngineError.protocolFailure("the signature is not for the shown request")
        }
        return .allow(
            notice: notice.id, eventSeq: shown.eventSeq, auth: approval.auth, details: approval.details
        )
    }

    /// The live notice is still the exact permission prompt shown.
    private func currentMatches(_ notice: Notice) -> Bool {
        guard let live = notices.first(where: { $0.id == notice.id }) else { return false }
        return canAnswer(notice) && notice.permission?.isSame(as: live.permission) == true && canAnswer(live)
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
        try await dismiss(notice) { [self] in
            _ = try await call(.dismiss(notice: notice.id))
        }
    }

    /// Dismiss with a custom send, so tests drive success and failure without a socket.
    /// A `not_found` refusal means the computer already removed the notice.
    func dismiss(_ notice: Notice, send: () async throws -> Void) async throws {
        dismissedNoticeIDs.insert(notice.id)
        do {
            try await removeOptimistically(notice) {
                do {
                    try await send()
                } catch let error as RPCError where error.code == "not_found" {
                    // The computer already removed it: it stays dismissed.
                }
            }
        } catch {
            dismissedNoticeIDs.remove(notice.id)
            throw error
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
        chatDrafts.values.forEach { $0.text = "" }
        chatDrafts = [:]
        store.forget(pairing.roomId)
        ProjectPins(host: pairing.roomId).clear()
        DismissedSwarms().removeHost(pairing.roomId)
        notices = []
        dismissedNoticeIDs = []
    }
}
