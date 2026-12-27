import Combine
import Foundation

/// A live agent session on one computer, for the Now tab.
struct NowSession: Identifiable, Hashable {
    let host: String
    let session: SessionInfo
    let projectName: String

    var id: String { host + "/" + session.id }
    var updated: Date? { session.updatedDate }
}

/// A swarm board on one computer, for the Now tab.
struct NowBoard: Identifiable, Hashable {
    let host: String
    let board: SwarmBoardSummary

    var id: String { host + "/" + board.id }
    var total: Int { board.ready + board.claimed + board.blocked + board.done + board.failed }
    /// Running: shown above Earlier. A stopped swarm is never active.
    var isActive: Bool { board.isRunning }

    /// Running boards first, then more waiting decisions, then newest first.
    static func sorted(_ boards: [NowBoard]) -> [NowBoard] {
        boards.sorted { lhs, rhs in
            if lhs.board.isRunning != rhs.board.isRunning { return lhs.board.isRunning }
            if lhs.board.isRunning && lhs.board.decisionsWaiting != rhs.board.decisionsWaiting {
                return lhs.board.decisionsWaiting > rhs.board.decisionsWaiting
            }
            return lhs.board.createdAt > rhs.board.createdAt
        }
    }
}

/// Counts for the Now metric strip, the tab badge and the Live Activity.
struct NowCounts: Equatable {
    var working = 0
    var needsYou = 0
    /// Sum of `doneToday` of every computer that reports it; nil when none does.
    var doneToday: Int?
    var swarmDone = 0
    var swarmTotal = 0
    /// No reachable computer is still connecting or loading, so a zero is
    /// real. Offline, locked or failed computers are skipped, not waited for.
    var settled = false
    /// Unblocked computers that are not online, so their sessions are unknown.
    var unreachable = 0
}

/// Sessions and swarm boards of every paired computer, merged for Now.
/// Notices stay in `HostsModel.inbox`; this adds what `hosts_info` and the
/// swarm list report, and polls them while the app is active.
@MainActor
final class NowModel: ObservableObject {
    static let shared = NowModel()
    static let pollEvery: Duration = .seconds(20)
    /// How long a connecting computer holds the counts before it is skipped.
    nonisolated static let connectGrace: TimeInterval = 15

    /// Waiting sessions that have no waiting notice (`HostsModel.needsYou`).
    @Published private(set) var waiting: [NowSession] = []
    /// Agent sessions whose state is `running`, newest first.
    @Published private(set) var working: [NowSession] = []
    @Published private(set) var boards: [NowBoard] = []
    @Published private(set) var counts = NowCounts()
    /// Refresh failures by computer id.
    @Published private(set) var errors: [String: String] = [:]
    /// Computers refreshed at least once since launch.
    @Published private(set) var loaded: Set<String> = []
    /// Incremented after each full foreground refresh and rebuild.
    @Published private(set) var refreshRevision: UInt64 = 0
    /// Stopped swarm boards hidden on this iPhone (`host/board`).
    @Published private(set) var dismissedBoards: Set<String> = DismissedSwarms().all()

    private weak var model: HostsModel?
    private var boardsByHost: [String: [SwarmBoardSummary]] = [:]
    /// Computers whose swarm list loaded at least once.
    private var swarmLoadedHosts: Set<String> = []
    private var modelWatchers: [AnyCancellable] = []
    private var hostWatchers: [AnyCancellable] = []
    private var online: Set<String> = []
    private var refreshing: Set<String> = []
    private var pendingRefresh: Set<String> = []
    /// When each computer started connecting (idle, connecting, waiting).
    private var connectingSince: [String: Date] = [:]
    private var rebuildPending = false

    func attach(_ model: HostsModel) {
        guard self.model !== model else { return }
        self.model = model
        modelWatchers = [
            model.$hosts.sink { [weak self] hosts in self?.rewatch(hosts) },
            model.$needsYou.sink { [weak self] _ in self?.scheduleRebuild() },
        ]
    }

    /// Refreshes every computer, then every `pollEvery` until cancelled.
    func poll() async {
        while !Task.isCancelled {
            await refreshAll()
            try? await Task.sleep(for: Self.pollEvery)
        }
    }

    func refreshAll() async {
        guard let model else { return }
        for host in model.hosts {
            await refresh(host)
        }
        rebuild()
    }

    func refresh(_ host: HostClient) async {
        guard host.pairing.blocked == nil, host.status == .online else { return }
        if refreshing.contains(host.id) {
            pendingRefresh.insert(host.id)
            return
        }
        refreshing.insert(host.id)
        defer {
            refreshing.remove(host.id)
            if host.pairing.blocked != nil || host.status != .online {
                pendingRefresh.remove(host.id)
            }
        }
        repeat {
            pendingRefresh.remove(host.id)
            var failure: String?
            if host.terminalAccess {
                do {
                    try await host.loadHosts()
                } catch {
                    failure = RemoteError.describe(error)
                }
            }
            if host.swarmAccess {
                do {
                    boardsByHost[host.id] = try await host.loadSwarmBoards()
                    swarmLoadedHosts.insert(host.id)
                } catch {
                    failure = failure ?? RemoteError.describe(error)
                }
            } else {
                boardsByHost[host.id] = nil
            }
            if errors[host.id] != failure { errors[host.id] = failure }
            if !loaded.contains(host.id) { loaded.insert(host.id) }
            rebuild()
        } while pendingRefresh.contains(host.id) && host.pairing.blocked == nil && host.status == .online
        refreshRevision &+= 1
    }

    private func rewatch(_ hosts: [HostClient]) {
        var all: [AnyCancellable] = []
        for host in hosts {
            all.append(
                Publishers.CombineLatest4(host.$hostsInfo, host.$notices, host.$capabilities, host.$pairing)
                    .sink { [weak self] _, _, _, _ in self?.scheduleRebuild() }
            )
            all.append(
                host.$status.sink { [weak self, weak host] status in
                    guard let self, let host else { return }
                    self.statusChanged(host, status)
                }
            )
        }
        hostWatchers = all
        scheduleRebuild()
    }

    /// A computer that just came online is refreshed at once, not at the next poll.
    private func statusChanged(_ host: HostClient, _ status: LinkStatus) {
        let id = host.id
        if Self.isConnecting(status) {
            if connectingSince[id] == nil { connectingSince[id] = Date() }
        } else {
            connectingSince[id] = nil
        }
        if status == .online {
            if !online.contains(id) {
                online.insert(id)
                Task { [weak self, weak host] in
                    // `@Published` fires before the value is stored.
                    await Task.yield()
                    guard let self, let host else { return }
                    await self.refresh(host)
                }
            }
        } else {
            online.remove(id)
        }
        scheduleRebuild()
    }

    /// Coalesces bursts and runs after `@Published` stored the new values.
    private func scheduleRebuild() {
        guard !rebuildPending else { return }
        rebuildPending = true
        Task { @MainActor [weak self] in
            guard let self else { return }
            self.rebuildPending = false
            self.rebuild()
        }
    }

    private func rebuild() {
        guard let model else { return }
        var waiting: [NowSession] = []
        var working: [NowSession] = []
        var boards: [NowBoard] = []
        var done: Int?
        var settled = true
        var unreachable = 0
        let now = Date()
        for host in model.hosts where host.pairing.blocked == nil {
            let isLoaded = loaded.contains(host.id)
            let since = connectingSince[host.id].map { now.timeIntervalSince($0) } ?? 0
            if Self.holdsCounts(status: host.status, loaded: isLoaded, connectingFor: since) {
                settled = false
            }
            guard host.status == .online else {
                unreachable += 1
                continue
            }
            if host.terminalAccess {
                if let info = host.hostsInfo {
                    let names = Dictionary(info.projects.map { ($0.id, $0.name) }, uniquingKeysWith: { first, _ in first })
                    let noticed = NoticeRules.covered(info.sessions, by: host.notices)
                    for session in info.sessions where session.live && !session.viewOnly {
                        let item = NowSession(
                            host: host.id,
                            session: session,
                            projectName: names[session.project] ?? session.project
                        )
                        if SessionStatePresentation.isWaiting(session) {
                            // Its notice already shows it: one row per session.
                            if !noticed.contains(session.id) { waiting.append(item) }
                        } else if session.agentState == "running" {
                            working.append(item)
                        }
                    }
                    if let today = info.doneToday { done = (done ?? 0) + today }
                }
            }
            if host.swarmAccess, let list = boardsByHost[host.id] {
                boards += list.map { NowBoard(host: host.id, board: $0) }
            }
        }
        working.sort { ($0.updated ?? .distantPast) > ($1.updated ?? .distantPast) }
        boards = NowBoard.sorted(boards)
        syncDismissedBoards(boards)
        let running = boards.filter(\.board.isRunning)
        let counts = NowCounts(
            working: working.count,
            needsYou: model.needsYou.count + waiting.count,
            doneToday: done,
            swarmDone: running.reduce(0) { $0 + $1.board.done },
            swarmTotal: running.reduce(0) { $0 + $1.total },
            settled: settled,
            unreachable: unreachable
        )
        if waiting != self.waiting { self.waiting = waiting }
        if working != self.working { self.working = working }
        if boards != self.boards { self.boards = boards }
        if counts != self.counts {
            let badge = counts.needsYou != self.counts.needsYou
            self.counts = counts
            if badge { model.applyBadge?(counts.needsYou) }
        }
    }

    /// Hides one stopped board until it runs again or the computer stops listing it.
    func dismissBoard(_ id: String) {
        let hidden = DismissedSwarms().hide(id)
        if hidden != dismissedBoards { dismissedBoards = hidden }
    }

    /// Drops dismissals for boards a loaded online computer no longer lists,
    /// and keeps dismissals for offline or not-yet-loaded computers.
    private func syncDismissedBoards(_ boards: [NowBoard]) {
        let ready = swarmLoadedHosts.intersection(online)
        let kept = DismissedSwarms().sync(
            listed: Set(boards.map(\.id)),
            active: Set(boards.filter(\.isActive).map(\.id)),
            loadedHosts: ready
        )
        if kept != dismissedBoards { dismissedBoards = kept }
    }

    nonisolated static func isConnecting(_ status: LinkStatus) -> Bool {
        switch status {
        case .idle, .connecting, .waitingForComputer: true
        case .online, .offline, .locked: false
        }
    }

    /// Whether one computer keeps the counts unsettled: an online computer
    /// until its first refresh ends (even if it failed), a connecting one for
    /// `connectGrace`. Offline and locked computers never hold the counts, so
    /// the Live Activity still updates and ends without them.
    nonisolated static func holdsCounts(status: LinkStatus, loaded: Bool, connectingFor: TimeInterval) -> Bool {
        if status == .online { return !loaded }
        return isConnecting(status) && connectingFor < connectGrace
    }
}
