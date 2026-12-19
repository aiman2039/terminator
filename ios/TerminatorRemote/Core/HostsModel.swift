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
    case inbox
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

    @Published private(set) var hosts: [HostClient] = []
    @Published private(set) var pairingProgress: PairingProgress?
    /// A pairing link opened from outside (QR camera app, `terminator://` URL).
    @Published var openedLink: PairingLink?
    /// The computer the Terminals tab shows.
    @Published var selected: String?
    @Published var selectedTab: RootTab = .inbox
    /// A deep link waiting for its screen to push it.
    @Published var pendingRoute: AppRoute?
    /// A link or missing route error shown as its own screen.
    @Published var routeError: String?
    @Published var presentedSession: PresentedSession?

    private let engine: RelayEngine
    private let store: HostStore
    private var pairTask: Task<Void, Never>?
    private var watchers: [AnyCancellable] = []
    private var pushToken: String?

    init(engine: RelayEngine = RelayCoreAdapter(), store: HostStore = HostStore()) {
        self.engine = engine
        self.store = store
        for pairing in store.loadAll() { add(pairing) }
        selected = hosts.first?.id
    }

    func host(_ id: String?) -> HostClient? {
        hosts.first { $0.id == id }
    }

    /// Notices of every computer, newest first.
    var inbox: [InboxItem] {
        hosts.flatMap { host in host.notices.map { InboxItem(host: host.id, notice: $0) } }
            .sorted { ($0.notice.createdMs ?? 0) > ($1.notice.createdMs ?? 0) }
    }

    func connectAll() {
        hosts.forEach { $0.connect() }
    }

    func disconnectAll() {
        hosts.forEach { $0.disconnect() }
    }

    func refreshAll() async {
        for host in hosts { await host.refresh() }
    }

    /// Hex APNs token for every computer, or "" to stop pushes.
    func setPushToken(_ token: String) {
        pushToken = token
        hosts.forEach { $0.setPushToken(token) }
    }

    func forget(_ host: HostClient) {
        host.forget()
        hosts.removeAll { $0.id == host.id }
        rewatch()
        if selected == host.id { selected = hosts.first?.id }
    }

    private func add(_ pairing: Pairing) {
        hosts.removeAll { $0.id == pairing.roomId }
        let client = HostClient(pairing: pairing, engine: engine, store: store)
        if let pushToken { client.setPushToken(pushToken) }
        hosts.append(client)
        rewatch()
    }

    /// Routes one `terminator://` link or pressed notification.
    func route(_ route: AppRoute) {
        guard let host = hostForRoute(route.room) else {
            routeError = route.room == nil
                ? "Pair a computer before you open this link."
                : "This link is for a computer that is not paired with this iPhone."
            return
        }
        selected = host.id
        switch route.destination {
        case let .pair(link):
            openedLink = link
            selectedTab = .inbox
        case let .session(id):
            selectedTab = .projects
            Task { await openSession(host: host, sessionID: id) }
        case .notice:
            selectedTab = .inbox
            pendingRoute = route
        case let .project(id, tab, path, line):
            selectedTab = .projects
            pendingRoute = AppRoute(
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
                pendingRoute = resolved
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
        if host.terminalAccess && host.hostsInfo == nil {
            try? await host.loadHosts()
        }
        guard let info = host.hostsInfo,
              let session = info.sessions.first(where: { $0.id == sessionID })
        else {
            routeError = "This session is not open on the computer."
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

    /// A change in any computer redraws the inbox.
    private func rewatch() {
        watchers = hosts.map { host in
            host.objectWillChange.sink { [weak self] _ in self?.objectWillChange.send() }
        }
    }

    // MARK: Pairing

    func startPairing(_ link: PairingLink, deviceName: String) {
        pairTask?.cancel()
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
        do {
            // One Secure Enclave key per computer.
            let created = try DeviceKey.create()
            let unlock = DeviceUnlock()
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
            host(saved.roomId)?.forget()
            try store.save(saved, pushKey: pushKey)
            opened.close()
            unlock.lock()
            add(saved)
            selected = saved.roomId
            pairingProgress = nil
            host(saved.roomId)?.connect()
        } catch is CancellationError {
            channel?.close()
        } catch RelayEngineError.wrongDaemon {
            channel?.close()
            pairingProgress = .failed("The computer's key does not match the QR code. This can be an attack. Nothing was paired.")
        } catch {
            channel?.close()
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
