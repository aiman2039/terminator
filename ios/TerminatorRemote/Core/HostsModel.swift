import Combine
import Foundation

enum PairingProgress: Equatable {
    case connecting
    case confirm(code: String)
    case failed(String)
}

/// One notice and the computer it came from (the unified inbox).
struct InboxItem: Identifiable, Hashable {
    let host: String
    let notice: Notice

    var id: String { host + "/" + notice.id }
}

extension Pairing: Identifiable {
    var id: String { roomId }

    /// A short name for switchers and inbox rows.
    var computerName: String {
        "Computer \(roomId.prefix(6))"
    }
}

enum RootTab: Hashable {
    case now
    case projects
}

enum FileRouteFailure: Error, Equatable {
    case missingProject
    case unknownProject
}

/// A session opened from outside (deep link or Ask agent).
struct PresentedSession: Identifiable {
    let id = UUID()
    let host: HostClient
    let screen: OpenedScreen
}

/// All paired computers, the pairing flow and the unified inbox.
@MainActor
final class HostsModel: ObservableObject {
    static let shared = HostsModel()
    nonisolated static let goneNoticeMessage = "Notice is gone."
    /// Neutral fallback for a notification tap that does not identify a live
    /// notice (for example when the extension did not add the notice id).
    nonisolated static let fallbackNoticeMessage = "Open Now to find this notice."
    nonisolated static let notificationTapTimeout: Duration = .seconds(5)
    nonisolated static let connectForSessionMessage = "Connect to the computer to open the session."

    @Published private(set) var hosts: [HostClient] = []
    @Published private(set) var pairingProgress: PairingProgress?
    /// A pairing link opened from outside (QR camera app, `terminator://` URL).
    @Published var openedLink: PairingLink?
    /// The computer the Terminals tab shows.
    @Published var selected: String?
    /// The app could not publish its managed policy to the shared keychain;
    /// notice text stays off in the notification extension.
    @Published private(set) var policySyncFailed = false
    @Published var selectedTab: RootTab = .now
    /// A deep link waiting for its screen to push it.
    @Published var pendingLinkRoute: AppRoute?
    /// A link or missing route error shown as its own screen.
    @Published var routeError: String?
    @Published var presentedSession: PresentedSession?

    /// Cached derived lists, rebuilt only when notices or capabilities change.
    @Published private(set) var inbox: [InboxItem] = []
    /// Number of notices answerable now (permission prompts) for the tab badge.
    @Published private(set) var answerableCount = 0
    /// Incremented only on host connection/block changes so views that show
    /// connection state redraw without watching every host property.
    @Published private(set) var hostRevision = 0

    /// A notification tap or deep request to open one notice in the Inbox.
    @Published var pendingRoute: NoticeRoute?
    /// A swarm push tap waiting for its board or task screen.
    @Published var pendingSwarmRoute: SwarmRoute?
    /// Sets the app icon badge to `answerableCount`; the app delegate installs
    /// it (only applied while the app is active), tests leave it nil.
    var applyBadge: (@MainActor (Int) -> Void)?
    /// Shown as a banner on the Inbox after a tap that could not open a notice.
    @Published var inboxNotice: String?
    /// True while a notification tap waits for the computer and refreshes notices.
    @Published private(set) var resolvingNotificationTap = false

    private let engine: RelayEngine
    private let store: HostStore
    private var pairTask: Task<Void, Never>?
    private var watchers: [AnyCancellable] = []
    private var snapshots: [String: NoticeHostSnapshot] = [:]
    private var pushToken: String?
    private var lastPolicy: ManagedPolicy?
    private var lastPublishAt: Date?
    private var policyTask: Task<Void, Never>?
    /// Refresh while foreground well before the extension freshness limit.
    static let snapshotRefreshEvery: TimeInterval = ManagedPolicyStore.snapshotMaxAge / 2

    init(engine: RelayEngine = RelayCoreAdapter(), store: HostStore = HostStore()) {
        self.engine = engine
        self.store = store
        let policy = ManagedPolicy.load()
        lastPolicy = policy
        policySyncFailed = !ManagedPolicyStore().publish(policy)
        lastPublishAt = Date()
        for pairing in store.loadAll() { add(pairing) }
        selected = hosts.first?.id
        rebuildInbox()
    }

    /// Publishes the snapshot only when policy changed or the extension
    /// snapshot is near expiry, then updates streams and notice text when
    /// policy changed. Unchanged periodic checks do no keychain write.
    func syncPolicy() {
        let policy = ManagedPolicy.load()
        let changed = policy != lastPolicy
        if changed { lastPolicy = policy }
        let due = lastPublishAt.map { Date().timeIntervalSince($0) >= Self.snapshotRefreshEvery } ?? true
        if changed || due {
            policySyncFailed = !ManagedPolicyStore().publish(policy)
            lastPublishAt = Date()
        }
        if changed {
            hosts.forEach { $0.policyDidChange(policy: policy) }
        }
    }

    /// UserDefaults notifications call this: unrelated keys are ignored.
    func policyDefaultsChanged() {
        guard ManagedPolicy.load() != lastPolicy else { return }
        syncPolicy()
    }

    /// Watches for policy changes while the app stays foreground: periodic
    /// checks; UserDefaults change notifications and scene activation also
    /// call `syncPolicy()`.
    func startPolicyObservation() {
        syncPolicy()
        policyTask?.cancel()
        policyTask = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(nanoseconds: 10_000_000_000)
                guard !Task.isCancelled else { return }
                self?.syncPolicy()
            }
        }
    }

    func stopPolicyObservation() {
        policyTask?.cancel()
        policyTask = nil
    }

    func host(_ id: String?) -> HostClient? {
        hosts.first { $0.id == id }
    }

    func connectAll() {
        hosts.forEach { $0.connect() }
    }

    func disconnectAll() {
        hosts.forEach { $0.disconnect() }
    }

    /// Invalidates cached Face ID approvals when the app becomes inactive.
    func lockAllUnlocks() {
        hosts.forEach { $0.lockUnlock() }
    }

    func refreshAll() async {
        for host in hosts { await host.refresh() }
    }

    /// Hex APNs token for every computer, or "" to stop pushes.
    func setPushToken(_ token: String) {
        pushToken = token
        hosts.forEach { $0.setPushToken(token) }
    }

    /// Waits for queued APNs token updates of every computer.
    func flushPushTokens() async {
        for host in hosts {
            await host.waitForPushToken()
        }
    }

    func forget(_ host: HostClient) async {
        await host.forget()
        hosts.removeAll { $0.id == host.id }
        snapshots[host.id] = nil
        rewatch()
        rebuildInbox()
        if selected == host.id { selected = hosts.first?.id }
    }

    // MARK: Notice routing

    /// Resolves a host and notice id against the live notice lists.
    func openNotice(hostId: String, noticeId: String) -> NoticeOpen {
        NoticeRouteResolver.resolve(
            hostId: hostId,
            noticeId: noticeId,
            hosts: hosts.map(\.noticeSnapshot)
        )
    }

    /// A notification tap: route by host and notice id only. Never reads the
    /// alert title or body. A tap without a notice id (for example when the
    /// extension did not decrypt it) or a missing notice opens the Inbox with
    /// a neutral message. Face ID still gates every open and answer.
    func handleNotificationTap(
        userInfo: [AnyHashable: Any],
        timeout: Duration = HostsModel.notificationTapTimeout
    ) async {
        if let push = PushTapRoute(userInfo: userInfo) {
            await openPushTap(push, timeout: timeout)
            return
        }
        resolvingNotificationTap = true
        defer { resolvingNotificationTap = false }
        inboxNotice = nil
        let tap = NoticeTap(userInfo: userInfo)
        if let tap, let target = host(tap.hostId), target.pairing.blocked == nil {
            if target.status != .online {
                target.connect()
                _ = await target.waitUntilOnline(timeout: timeout)
            }
            if target.status == .online {
                await target.refresh()
            }
        }
        guard let tap else {
            showInboxNotice(Self.fallbackNoticeMessage)
            return
        }
        if let target = host(tap.hostId), target.pairing.blocked == nil, target.status != .online {
            showInboxNotice("Connect to the computer to open the notice.")
            return
        }
        switch openNotice(hostId: tap.hostId, noticeId: tap.noticeId) {
        case .permission, .peek:
            inboxNotice = nil
            pendingRoute = NoticeRoute(hostId: tap.hostId, noticeId: tap.noticeId)
        case .gone:
            showInboxNotice(Self.fallbackNoticeMessage)
        }
    }

    /// A swarm or session push tap: picks the computer, then opens the board,
    /// task or session by id. The screens load their own data; Face ID still
    /// gates every terminal open and the daemon checks scope.
    func openPushTap(_ push: PushTapRoute, timeout: Duration = HostsModel.notificationTapTimeout) async {
        let hostId: String
        switch push {
        case let .swarm(route): hostId = route.hostId
        case let .session(id, _): hostId = id
        }
        guard let target = host(hostId) else {
            routeError = "This notification is for a computer that is not paired with this iPhone."
            return
        }
        selected = target.id
        if target.pairing.blocked == nil, target.status != .online {
            target.connect()
            _ = await target.waitUntilOnline(timeout: timeout)
        }
        switch push {
        case let .swarm(route):
            pendingSwarmRoute = route
        case let .session(_, sessionId):
            // Like a notice tap: an unreachable computer asks to connect
            // instead of saying the session is not open.
            if target.pairing.blocked == nil, target.status != .online {
                showInboxNotice(Self.connectForSessionMessage)
                return
            }
            route(AppRoute(room: hostId, destination: .session(sessionId)))
        }
    }

    func showInboxNotice(_ message: String) {
        pendingRoute = nil
        inboxNotice = message
    }

    private func add(_ pairing: Pairing) {
        hosts.removeAll { $0.id == pairing.roomId }
        let client = HostClient(pairing: pairing, engine: engine, store: store)
        if let pushToken { client.setPushToken(pushToken) }
        hosts.append(client)
        snapshots[client.id] = client.noticeSnapshot
        rewatch()
        rebuildInbox()
    }

    /// Routes one `terminator://` link or pressed notification.
    func route(_ route: AppRoute) {
        if case let .pair(link) = route.destination {
            // A pairing link waits in PairView for an explicit tap; it never
            // starts pairing or creates a key on open.
            openedLink = link
            selectedTab = .now
            return
        }
        guard let host = hostForRoute(route.room) else {
            routeError = route.room == nil
                ? "Pair a computer before you open this link."
                : "This link is for a computer that is not paired with this iPhone."
            return
        }
        selected = host.id
        switch route.destination {
        case .pair:
            break
        case let .session(id):
            selectedTab = .projects
            Task { await openSession(host: host, sessionID: id) }
        case let .notice(id):
            selectedTab = .now
            inboxNotice = nil
            pendingRoute = NoticeRoute(hostId: host.id, noticeId: id)
        case let .project(id, tab, path, line):
            selectedTab = .projects
            pendingLinkRoute = AppRoute(
                room: route.room,
                destination: .project(id: id, tab: tab, path: path, line: line)
            )
        case let .file(project, path, line, column):
            selectedTab = .projects
            switch Self.fileRoute(
                room: route.room,
                project: project,
                path: path,
                line: line,
                column: column,
                projects: host.hostsInfo?.projects
            ) {
            case let .success(resolved):
                pendingLinkRoute = resolved
            case .failure(.missingProject):
                routeError = "This file link needs a project. Open the project in Review first."
            case .failure(.unknownProject):
                routeError = "This project is not on the computer."
            }
        }
    }

    /// Resolves a `terminator://file` link to a project route. When the
    /// link omits `project`, it is valid only if the computer has one
    /// usable project. A column is never treated as a line number.
    nonisolated static func fileRoute(
        room: String?,
        project: String?,
        path: String,
        line: Int?,
        column: Int?,
        projects: [ProjectInfo]?
    ) -> Result<AppRoute, FileRouteFailure> {
        let resolved: String
        if let project {
            if let projects, !projects.contains(where: { $0.id == project }) {
                return .failure(.unknownProject)
            }
            resolved = project
        } else {
            let usable = (projects ?? []).filter { !$0.missing }
            guard usable.count == 1, let only = usable.first else {
                return .failure(.missingProject)
            }
            resolved = only.id
        }
        _ = column
        return .success(AppRoute(
            room: room,
            destination: .project(id: resolved, tab: .files, path: path, line: line)
        ))
    }

    /// A notification tap routes by room and notice, after a refresh.
    func openNotification(room: String?, notice: String?) {
        guard let notice, !notice.isEmpty else { return }
        route(AppRoute(room: room, destination: .notice(notice)))
    }

    private func hostForRoute(_ room: String?) -> HostClient? {
        if let room {
            return host(room)
        }
        if hosts.count == 1 { return hosts.first }
        return host(selected) ?? hosts.first
    }

    private func openSession(host: HostClient, sessionID: String) async {
        func find() -> SessionInfo? {
            host.hostsInfo?.sessions.first { $0.id == sessionID }
        }
        // The cached list can predate the session: reload before calling it missing.
        if find() == nil, host.terminalAccess, host.status == .online {
            try? await host.loadHosts()
        }
        guard let info = host.hostsInfo, let session = find() else {
            if host.pairing.blocked == nil, host.status != .online {
                showInboxNotice(Self.connectForSessionMessage)
            } else {
                routeError = "This session is not open on the computer."
            }
            return
        }
        presentedSession = PresentedSession(
            host: host,
            screen: OpenedScreen(session: session, control: info.canControl)
        )
    }

    /// Ask agent pre-fills a live chat composer; it never sends.
    /// Returns false when there is no controlled chat session to open.
    @discardableResult
    func askAgent(host: HostClient, projectID: String, prompt: String) -> Bool {
        guard let info = host.hostsInfo, info.canControl,
              let session = info.sessions.first(where: {
                  $0.project == projectID && $0.kind == "agent" && $0.chat && $0.live
              })
        else { return false }
        host.pendingComposerDraft = prompt
        presentedSession = PresentedSession(
            host: host,
            screen: OpenedScreen(session: session, control: true)
        )
        return true
    }

    /// A change in any computer redraws the views; notice changes rebuild the
    /// cached inbox and answerable badge count.
    private func rewatch() {
        var all: [AnyCancellable] = []
        for host in hosts {
            // Notices and capabilities feed the cached inbox and badge count.
            all.append(
                Publishers.CombineLatest(host.$notices, host.$capabilities)
                    .sink { [weak self, weak host] notices, capabilities in
                        guard let self, let host else { return }
                        self.snapshots[host.id] = NoticeHostSnapshot(
                            id: host.id,
                            notices: notices,
                            capabilities: capabilities
                        )
                        self.rebuildInbox()
                    }
            )
            // Only connection state, first load and blocks redraw list shells;
            // rows observe their own HostClient for the rest.
            all.append(
                Publishers.CombineLatest3(host.$status, host.$hasLoadedNotices, host.$pairing)
                    .sink { [weak self] _, _, _ in
                        self?.hostRevision &+= 1
                    }
            )
        }
        watchers = all
    }

    private func rebuildInbox() {
        let live = hosts.compactMap { snapshots[$0.id] }
        let items = NoticeInbox.items(hosts: live)
        let count = NoticeInbox.answerableCount(hosts: live)
        if items != inbox { inbox = items }
        if count != answerableCount {
            answerableCount = count
            applyBadge?(count)
        }
    }

    // MARK: Pairing

    func startPairing(_ link: PairingLink, deviceName: String) {
        pairTask?.cancel()
        if let problem = ManagedPolicy.load().relayProblem(link.relayURL) {
            pairingProgress = .failed(problem)
            return
        }
        pairingProgress = .connecting
        pairTask = Task { await pair(link, deviceName: deviceName) }
    }

    func cancelPairing() {
        pairTask?.cancel()
        pairTask = nil
        pairingProgress = nil
    }

    private func pair(_ link: PairingLink, deviceName: String) async {
        let name = deviceName.isEmpty ? "iPhone" : deviceName
        var channel: SecureChannel?
        let unlock = DeviceUnlock()
        defer {
            unlock.lock()
            channel?.close()
        }
        do {
            // One Secure Enclave key per computer, made only after an explicit tap.
            let created = try DeviceKey.create()
            let key = try await unlock.key(blob: created.blob, reason: "Pair with your computer")
            let opened = SecureChannel(
                socketURL: link.socketURL,
                roomId: link.roomId,
                session: try engine.makeSession(roomId: link.roomId, daemonFingerprint: link.daemonFingerprint)
            )
            channel = opened
            let proof = PairingProof(secret: link.secret, deviceName: name)
            let hash = try await opened.open(role: .pairing(token: link.pairingToken), signer: key, pairing: proof) {}
            pairingProgress = .confirm(code: engine.sas(roomId: link.roomId, handshakeHash: hash))
            let pushKey = try await Self.waitForApproval(opened)
            let saved = Pairing(
                relayURL: link.relayURL,
                roomId: link.roomId,
                daemonFingerprint: link.daemonFingerprint,
                deviceId: key.deviceId,
                deviceName: name,
                keyBlob: created.blob,
                pairedAt: Date()
            )
            if let old = host(saved.roomId) {
                await old.forget()
            }
            try store.save(saved, pushKey: pushKey)
            opened.close()
            channel = nil
            add(saved)
            selected = saved.roomId
            pairingProgress = nil
            host(saved.roomId)?.connect()
        } catch is CancellationError {
            pairingProgress = nil
        } catch RelayEngineError.wrongDaemon {
            pairingProgress = .failed("The computer's key does not match the QR code. This can be an attack. Nothing was paired.")
        } catch {
            pairingProgress = .failed(RemoteError.describe(error))
        }
    }

    /// Waits for `{"op":"paired","push_key":…}` (Approve on the computer).
    private static func waitForApproval(_ channel: SecureChannel) async throws -> Data {
        try await withTaskCancellationHandler {
            while true {
                let message = try IncomingMessage.decode(try await channel.receive())
                switch message.op {
                case "paired":
                    guard let key = message.pushKey.flatMap(Base64URL.decode), key.count == 32 else {
                        throw PairingFailure.badApproval
                    }
                    return key
                case "pairing_rejected":
                    throw PairingFailure.rejected
                default:
                    continue
                }
            }
        } onCancel: {
            channel.close()
        }
    }
}
