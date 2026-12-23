import Combine
import Foundation

enum PairingProgress: Equatable {
    case connecting
    case confirm(code: String)
    /// Paired: the user can name the computer now.
    case name(roomId: String)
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
    /// Neutral fallback for a notification tap that does not identify a live
    /// notice (for example when the extension did not add the notice id).
    nonisolated static let fallbackNoticeMessage = "Open Now to find this notice."
    /// The swarm screen shows its own connection state after this.
    nonisolated static let swarmTapTimeout: Duration = .seconds(5)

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
    /// Notices of agents that wait for the user, one per session.
    @Published private(set) var needsYou: [InboxItem] = []
    /// The first computer was just paired: its naming step still shows.
    @Published private(set) var namingFirst = false
    /// Incremented only on host connection/block changes so views that show
    /// connection state redraw without watching every host property.
    @Published private(set) var hostRevision = 0

    /// A notice, or a target that waits, for the root view to present on top.
    @Published var pendingTap: TapTarget?
    /// The target that waits for its computer; nil once it opened.
    @Published var opening: TapTarget?
    /// A session ready to present, after the open sheet or cover closed.
    @Published var pendingSession: PresentedSession?
    /// A swarm push tap waiting for its board or task screen.
    @Published var pendingSwarmRoute: SwarmRoute?
    /// True until the app is active and unlocked: taps and links wait.
    var tapsHeld = false
    var tapTask: Task<Void, Never>?
    /// Sets the app icon badge to the Needs you count; the app delegate
    /// installs it (only applied while the app is active), tests leave it nil.
    var applyBadge: (@MainActor (Int) -> Void)?
    /// Shown as a banner on Now after a tap that could not open a notice.
    @Published var inboxNotice: String?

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
        if opening?.hostId == host.id { cancelOpening() }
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

    func showInboxNotice(_ message: String) {
        pendingTap = nil
        opening = nil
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
            open(TapTarget(hostId: host.id, kind: .session(id)))
        case let .notice(id):
            selectedTab = .now
            open(TapTarget(hostId: host.id, kind: .notice(id)))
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

    private func hostForRoute(_ room: String?) -> HostClient? {
        if let room {
            return host(room)
        }
        if hosts.count == 1 { return hosts.first }
        return host(selected) ?? hosts.first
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
    /// cached inbox and Needs you.
    private func rewatch() {
        var all: [AnyCancellable] = []
        for host in hosts {
            // Notices, capabilities and session ids feed the cached inbox and Needs you.
            all.append(
                Publishers.CombineLatest3(host.$notices, host.$capabilities, host.$hostsInfo)
                    .sink { [weak self, weak host] notices, capabilities, info in
                        guard let self, let host else { return }
                        self.snapshots[host.id] = NoticeHostSnapshot(
                            id: host.id,
                            notices: notices,
                            capabilities: capabilities,
                            sessionIds: Set(info?.sessions.map(\.id) ?? [])
                        )
                        self.rebuildInbox()
                    }
            )
            // Only connection state, first load, blocks and names redraw list shells;
            // rows observe their own HostClient for the rest.
            all.append(
                Publishers.CombineLatest4(host.$status, host.$hasLoadedNotices, host.$pairing, host.$customName)
                    .sink { [weak self] _, _, _, _ in
                        self?.hostRevision &+= 1
                    }
            )
        }
        watchers = all
    }

    private func rebuildInbox() {
        let live = hosts.compactMap { snapshots[$0.id] }
        let items = NoticeInbox.items(hosts: live)
        let waiting = NoticeInbox.needsYou(items, hosts: live)
        if items != inbox { inbox = items }
        if waiting != needsYou { needsYou = waiting }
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

    /// Ends the naming step after pairing. An empty name keeps the default.
    func finishNaming(_ name: String?) {
        guard case let .name(roomId) = pairingProgress else { return }
        if let name { try? host(roomId)?.rename(name) }
        pairingProgress = nil
        namingFirst = false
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
            // Pairing the same computer again keeps its name.
            let oldName = store.name(saved.roomId)
            if let old = host(saved.roomId) {
                await old.forget()
            }
            try store.save(saved, pushKey: pushKey)
            try? store.setName(oldName, for: saved.roomId)
            opened.close()
            channel = nil
            namingFirst = hosts.isEmpty
            add(saved)
            selected = saved.roomId
            pairingProgress = .name(roomId: saved.roomId)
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
