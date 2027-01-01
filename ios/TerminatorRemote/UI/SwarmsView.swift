import SwiftUI

/// The Swarms tab: lists local Agent Swarm boards on the selected computer.
struct SwarmsView: View {
    @EnvironmentObject private var hosts: HostsModel

    var body: some View {
        NavigationStack {
            Group {
                if let host = hosts.host(hosts.selected) ?? hosts.hosts.first {
                    if let block = host.pairing.blocked {
                        BlockedView(host: host, block: block)
                    } else {
                        SwarmBoardListView(host: host).id(host.id)
                    }
                } else {
                    EmptyStateView(
                        icon: "desktopcomputer",
                        title: "No computer",
                        message: "Pair a computer to follow its swarms here."
                    )
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .background(Theme.groupedBackground)
                    .navigationTitle("Swarms")
                }
            }
        }
    }
}

private struct SwarmBoardListView: View {
    @ObservedObject var host: HostClient
    @ObservedObject private var now = NowModel.shared
    @Environment(\.scenePhase) private var scenePhase
    @State private var boards: [SwarmBoardSummary] = []
    @State private var loaded = false
    @State private var loading = false
    @State private var pendingRefresh = false
    @State private var error: String?
    @State private var visible = false

    private static let pollInterval: Duration = .seconds(10)

    private var isOnline: Bool { host.status == .online }

    private var isConnecting: Bool {
        host.status == .connecting || host.status == .idle
    }

    private var runningBoards: [SwarmBoardSummary] { boards.filter(\.isRunning) }
    /// Stopped boards that are not dismissed; a running id always shows.
    private var stoppedBoards: [SwarmBoardSummary] {
        boards.filter { !$0.isRunning && !now.dismissedBoards.contains("\(host.id)/\($0.id)") }
    }

    var body: some View {
        content
            .navigationTitle("Swarms")
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    Button { Task { await refresh() } } label: {
                        Image(systemName: "arrow.clockwise")
                    }
                    .accessibilityLabel("Refresh swarms")
                    .disabled(!isOnline || !host.swarmAccess || loading)
                }
            }
            .onAppear {
                visible = true
                if loaded && isOnline && host.swarmAccess {
                    Task { await refresh() }
                }
            }
            .onDisappear { visible = false }
            .task(id: "\(host.id)-\(isOnline)-\(host.swarmAccess)-\(scenePhase == .active)-\(visible)") {
                guard visible, scenePhase == .active, isOnline, host.swarmAccess else { return }
                await refresh()
                while !Task.isCancelled {
                    try? await Task.sleep(for: Self.pollInterval)
                    guard !Task.isCancelled else { return }
                    guard visible, scenePhase == .active, isOnline, host.swarmAccess else { continue }
                    await refresh()
                }
            }
    }

    @ViewBuilder
    private var content: some View {
        if !loaded && !isOnline {
            VStack(spacing: 0) {
                ConnectionBanner(status: host.status, name: host.name, reconnect: { host.connect() })
                    .padding(.horizontal, 16)
                    .padding(.vertical, 6)
                if isConnecting {
                    LoadingStateView(title: "Connecting…")
                } else {
                    EmptyStateView(
                        icon: "wifi.slash",
                        title: "\(host.name) is not connected",
                        message: "Swarms show here when the computer is online."
                    )
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                }
            }
            .background(Theme.groupedBackground)
        } else if !loaded && !host.hasLoadedNotices {
            LoadingStateView(title: "Loading swarms…")
        } else if !host.swarmAccess {
            EmptyStateView(
                icon: "lock.shield",
                title: "Swarms are off for this iPhone",
                message: "On the computer, give this iPhone View or Full control access to see swarms."
            )
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(Theme.groupedBackground)
        } else if !loaded, let error {
            ErrorStateView(
                title: "Couldn't load swarms",
                message: error,
                retry: { Task { await refresh() } }
            )
        } else if !loaded {
            LoadingStateView(title: "Loading swarms…")
        } else {
            boardList
        }
    }

    private var boardList: some View {
        List {
            ConnectionBanner(status: host.status, name: host.name, reconnect: { host.connect() })
                .listRowInsets(EdgeInsets(top: 6, leading: 16, bottom: 6, trailing: 16))
                .listRowBackground(Color.clear)
            if let error {
                InlineBanner(
                    text: error,
                    icon: "exclamationmark.triangle.fill",
                    tone: .danger,
                    actionTitle: "Retry",
                    action: { Task { await refresh() } }
                )
                .listRowInsets(EdgeInsets(top: 6, leading: 16, bottom: 6, trailing: 16))
                .listRowBackground(Color.clear)
            }
            if runningBoards.isEmpty && stoppedBoards.isEmpty {
                EmptyStateView(
                    icon: "square.grid.3x3",
                    title: "No swarms",
                    message: "Start a swarm on \(host.name) to follow it here."
                )
                .listRowBackground(Color.clear)
            } else {
                if !runningBoards.isEmpty {
                    Section("Running") {
                        ForEach(runningBoards) { board in
                            boardRow(board)
                        }
                    }
                }
                if !stoppedBoards.isEmpty {
                    Section("Stopped") {
                        ForEach(stoppedBoards) { board in
                            boardRow(board)
                        }
                    }
                }
            }
        }
        .refreshable { await refresh() }
    }

    @ViewBuilder
    private func boardRow(_ board: SwarmBoardSummary) -> some View {
        NavigationLink {
            SwarmBoardScreen(host: host, boardId: board.id, title: board.name)
        } label: {
            SwarmBoardRow(board: board)
        }
    }

    private func refresh() async {
        guard host.swarmAccess else { return }
        if loading {
            pendingRefresh = true
            return
        }
        loading = true
        defer { loading = false }
        repeat {
            pendingRefresh = false
            do {
                boards = try await host.loadSwarmBoards()
                error = nil
                loaded = true
            } catch {
                self.error = error.localizedDescription
                Announce.say("Couldn't load swarms.")
            }
        } while pendingRefresh && host.swarmAccess
    }
}

private struct SwarmBoardRow: View {
    let board: SwarmBoardSummary

    private var waitingBlocked: Int { max(0, board.blocked - board.decisionsWaiting) }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Text(board.name)
                    .font(.headline)
                    .foregroundStyle(Theme.textPrimary)
                Spacer()
                StatusBadge(
                    text: SwarmStateText.board(board.status),
                    icon: board.isRunning ? "play.circle.fill" : "stop.circle",
                    tone: board.isRunning ? .success : .neutral
                )
            }
            if board.isRunning && board.decisionsWaiting > 0 {
                Label(
                    board.decisionsWaiting == 1
                        ? "1 decision needs your answer"
                        : "\(board.decisionsWaiting) decisions need your answer",
                    systemImage: "exclamationmark.bubble.fill"
                )
                .font(.caption.weight(.semibold))
                .foregroundStyle(Theme.warning)
            }
            Text("Working \(board.claimed) · Ready \(board.ready) · Blocked \(waitingBlocked) · Failed \(board.failed)")
                .font(.caption)
                .foregroundStyle(Theme.textSecondary)
            SwarmProgressBar(done: board.done, total: board.taskCount)
        }
        .padding(.vertical, 4)
    }
}

private enum SwarmFilter: String, CaseIterable, Identifiable {
    case decisions = "Decisions"
    case blocked = "Blocked"
    case working = "Working"
    case ready = "Ready"
    case done = "Done"
    case failed = "Failed"

    var id: String { rawValue }

    var icon: String {
        switch self {
        case .decisions: return "exclamationmark.bubble"
        case .blocked: return SwarmStateText.icon("blocked")
        case .working: return SwarmStateText.icon("claimed")
        case .ready: return SwarmStateText.icon("ready")
        case .done: return SwarmStateText.icon("done")
        case .failed: return SwarmStateText.icon("failed")
        }
    }

    var tone: Tone {
        switch self {
        case .decisions: return .warning
        case .blocked: return .warning
        case .working: return .info
        case .ready: return .neutral
        case .done: return .success
        case .failed: return .danger
        }
    }

    var emptyText: String {
        switch self {
        case .decisions: return "No decisions need your answer."
        case .blocked: return "No blocked tasks."
        case .working: return "No tasks are being worked on."
        case .ready: return "No tasks are waiting to start."
        case .done: return "No finished tasks yet."
        case .failed: return "No failed tasks."
        }
    }

    func matches(_ task: SwarmTask) -> Bool {
        let waitingDecision = task.isDecision && task.state == "blocked"
        switch self {
        case .decisions: return waitingDecision
        case .blocked: return task.state == "blocked" && !waitingDecision
        case .working: return task.state == "claimed"
        case .ready: return task.state == "ready"
        case .done: return task.state == "done"
        case .failed: return task.state == "failed"
        }
    }
}

struct SwarmBoardScreen: View {
    @ObservedObject var host: HostClient
    let boardId: String
    let title: String

    @State private var detail: SwarmBoardDetail?
    @State private var filter: SwarmFilter = .working
    @State private var didAutoSelect = false
    @State private var confirmStop = false
    @State private var error: String?
    /// False once this computer refused `swarm_changes` (older daemon).
    @State private var changesSupported = true
    @State private var visible = false
    @State private var pollFailures = 0
    @State private var loadGeneration: UInt64 = 0
    @State private var loadingBoard = false
    @Environment(\.scenePhase) private var scenePhase
    @Environment(\.dismiss) private var dismiss

    private var tasks: [SwarmTask] { detail?.tasks ?? [] }
    private static let pollInterval: Duration = .seconds(4)

    private var filteredTasks: [SwarmTask] {
        tasks.filter { filter.matches($0) }
    }

    private func count(_ filter: SwarmFilter) -> Int {
        tasks.filter { filter.matches($0) }.count
    }

    var body: some View {
        content
            .background(Theme.groupedBackground)
            .navigationTitle(detail?.name ?? title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItemGroup(placement: .topBarTrailing) {
                    Button { Task { await load() } } label: {
                        Image(systemName: "arrow.clockwise")
                    }
                    .accessibilityLabel("Refresh swarm")
                    if detail?.isRunning == true && detail?.canControl == true {
                        Menu {
                            Button(role: .destructive) { confirmStop = true } label: {
                                Label("Stop swarm…", systemImage: "stop.circle")
                            }
                        } label: {
                            Image(systemName: "ellipsis.circle")
                        }
                        .accessibilityLabel("More actions")
                    } else if let detail, !detail.isRunning {
                        Menu {
                            Button(role: .destructive) { dismissBoard() } label: {
                                Label("Dismiss stopped swarm", systemImage: "trash")
                            }
                        } label: {
                            Image(systemName: "ellipsis.circle")
                        }
                        .accessibilityLabel("More actions")
                    }
                }
            }
            .confirmationDialog("Stop this swarm?", isPresented: $confirmStop, titleVisibility: .visible) {
                Button("Stop swarm", role: .destructive) {
                    Task { await stopSwarm() }
                }
                Button("Cancel", role: .cancel) {}
            } message: {
                Text("No new workers will start. Open terminals stay open.")
            }
            .onAppear {
                visible = true
                if detail != nil && !loadingBoard { Task { await refreshChanges() } }
            }
            .onDisappear { visible = false }
            .onChange(of: scenePhase) { _, phase in
                if visible && phase == .active && host.status == .online {
                    Task { await refreshChanges() }
                }
            }
            .onChange(of: host.status) { _, status in
                if visible && scenePhase == .active && status == .online {
                    Task { await refreshChanges() }
                }
            }
            .task {
                await load()
                await poll()
            }
    }

    @ViewBuilder
    private var content: some View {
        if let detail {
            VStack(spacing: 0) {
                filterChips
                List {
                    Section { boardHeader(detail) }
                    if let error {
                        InlineBanner(
                            text: error,
                            icon: "exclamationmark.triangle.fill",
                            tone: .danger,
                            actionTitle: "Retry",
                            action: { Task { await load() } }
                        )
                        .listRowInsets(EdgeInsets(top: 6, leading: 16, bottom: 6, trailing: 16))
                        .listRowBackground(Color.clear)
                    }
                    Section("\(filter.rawValue) (\(filteredTasks.count))") {
                        if filteredTasks.isEmpty {
                            Text(filter.emptyText).foregroundStyle(Theme.textSecondary)
                        } else {
                            ForEach(filteredTasks) { task in
                                NavigationLink {
                                    SwarmTaskThreadScreen(
                                        host: host,
                                        boardId: boardId,
                                        taskKey: task.key,
                                        canControl: detail.canControl
                                    )
                                } label: {
                                    SwarmTaskRow(task: task)
                                }
                            }
                        }
                    }
                }
                .refreshable { await load() }
            }
        } else if let error {
            ErrorStateView(
                title: "Couldn't load this swarm",
                message: error,
                retry: { Task { await load() } }
            )
        } else {
            LoadingStateView(title: "Loading swarm…")
        }
    }

    private var filterChips: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 8) {
                ForEach(SwarmFilter.allCases) { item in
                    SwarmFilterChip(
                        title: item.rawValue,
                        icon: item.icon,
                        count: count(item),
                        selected: filter == item,
                        tone: item.tone
                    ) {
                        filter = item
                    }
                }
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 8)
        }
    }

    @ViewBuilder
    private func boardHeader(_ detail: SwarmBoardDetail) -> some View {
        let working = detail.tasks.filter { $0.state == "claimed" }.count
        let done = detail.tasks.filter { $0.state == "done" }.count
        VStack(alignment: .leading, spacing: 10) {
            let goal = detail.goal.trimmingCharacters(in: .whitespacesAndNewlines)
            if !goal.isEmpty {
                Text(goal)
                    .font(.subheadline)
                    .foregroundStyle(Theme.textPrimary)
            }
            HStack(spacing: 8) {
                StatusBadge(
                    text: SwarmStateText.board(detail.status),
                    icon: detail.isRunning ? "play.circle.fill" : "stop.circle",
                    tone: detail.isRunning ? .success : .neutral
                )
                Text("Workers \(working)/\(detail.maxWorkers)")
                    .font(.caption)
                    .foregroundStyle(Theme.textSecondary)
                    .accessibilityLabel("\(working) of \(detail.maxWorkers) workers busy")
                if detail.autoWorktree {
                    Text("· Own worktrees")
                        .font(.caption)
                        .foregroundStyle(Theme.textSecondary)
                }
            }
            SwarmProgressBar(done: done, total: detail.tasks.count)
            if let revision = detail.revision, revision > 0 {
                Text("Updated \(Date(timeIntervalSince1970: TimeInterval(revision)), style: .relative) ago")
                    .font(.caption2)
                    .foregroundStyle(Theme.textSecondary)
            }
        }
        .padding(.vertical, 4)
    }

    private func load() async {
        let gen = loadGeneration
        loadingBoard = true
        defer { loadingBoard = false }
        do {
            let loaded = try await host.loadSwarmBoard(boardId)
            guard gen == loadGeneration else { return }
            detail = loaded
            error = nil
            pollFailures = 0
            if !didAutoSelect {
                didAutoSelect = true
                if loaded.tasks.contains(where: { SwarmFilter.decisions.matches($0) }) {
                    filter = .decisions
                } else if !loaded.tasks.contains(where: { SwarmFilter.working.matches($0) }),
                          let first = SwarmFilter.allCases.first(where: { f in
                              loaded.tasks.contains(where: { f.matches($0) })
                          }) {
                    filter = first
                }
            }
        } catch {
            let hadError = self.error != nil
            self.error = error.localizedDescription
            if !hadError { Announce.say("Couldn't load this swarm.") }
        }
    }

    /// Polls `swarm_changes` every few seconds while this board is on screen
    /// and the app is active; an older computer gets full snapshots instead.
    private func poll() async {
        while !Task.isCancelled {
            try? await Task.sleep(for: Self.pollInterval)
            guard !Task.isCancelled else { return }
            guard visible, scenePhase == .active, host.status == .online else { continue }
            await refreshChanges()
        }
    }

    private func refreshChanges() async {
        let gen = loadGeneration
        guard changesSupported, let current = detail, let revision = current.revision else {
            await load()
            return
        }
        do {
            // Revisions are whole seconds: overlap one so same-second updates are not missed.
            let since = revision > 0 ? revision - 1 : 0
            let changes = try await host.loadSwarmChanges(board: boardId, since: since)
            pollFailures = 0
            if changes.truncated {
                await load()
            } else if let latest = detail {
                guard gen == loadGeneration else { return }
                detail = latest.merged(with: changes)
                error = nil
            }
        } catch let caught where SwarmChangesSupport.isUnsupported(caught) {
            changesSupported = false
            await load()
        } catch {
            // A missed poll keeps the last board; the second failure in a row
            // reloads once so an error banner shows instead of a frozen "running"
            // status.
            pollFailures += 1
            if pollFailures == 2 { await load() }
        }
    }

    private func dismissBoard() {
        NowModel.shared.dismissBoard("\(host.id)/\(boardId)")
        Announce.say("Swarm dismissed.")
        dismiss()
    }

    private func stopSwarm() async {
        do {
            try await host.stopSwarmBoard(boardId)
            loadGeneration &+= 1
            detail?.status = "stopped"
            Announce.say("Swarm stopped.")
            await load()
            if detail?.isRunning == true { detail?.status = "stopped" }
            await NowModel.shared.refresh(host)
        } catch {
            self.error = error.localizedDescription
            Announce.say("Couldn't stop the swarm.")
        }
    }
}

private struct SwarmTaskRow: View {
    let task: SwarmTask

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack {
                Text(task.key)
                    .font(.headline)
                    .foregroundStyle(Theme.textPrimary)
                StatusBadge(
                    text: task.role,
                    icon: task.isDecision ? "exclamationmark.bubble.fill" : "person.fill",
                    tone: task.isDecision ? .warning : .info
                )
                Spacer()
                StatusBadge(
                    text: SwarmStateText.task(task.state),
                    icon: SwarmStateText.icon(task.state),
                    tone: SwarmStateText.tone(task.state)
                )
            }
            Text(task.brief)
                .font(.subheadline)
                .lineLimit(2)
                .foregroundStyle(Theme.textSecondary)
            if let actor = task.claimedBy {
                Text("Worked on by \(actor)")
                    .font(.caption)
                    .foregroundStyle(Theme.info)
            }
            if let reason = task.blockReason {
                Text(reason)
                    .font(.caption)
                    .foregroundStyle(Theme.warning)
                    .lineLimit(2)
            }
            if let activity = task.activity, activity != task.blockReason {
                Label(activity, systemImage: "text.bubble")
                    .font(.caption)
                    .foregroundStyle(Theme.textSecondary)
                    .lineLimit(1)
                    .accessibilityLabel("Latest: \(activity)")
            }
            if task.isWaitingDecision, task.recommendation != nil || !task.options.isEmpty {
                Text(task.recommendation.map { "Recommended: \($0)" } ?? "\(task.options.count) options")
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(Theme.warning)
                    .lineLimit(1)
            }
        }
        .padding(.vertical, 3)
    }
}

private struct SwarmTaskThreadScreen: View {
    @ObservedObject var host: HostClient
    let boardId: String
    let taskKey: String
    let canControl: Bool

    @State private var thread: SwarmThread?
    @State private var draft = ""
    @State private var busy = false
    @State private var error: String?
    @State private var retry: SwarmTaskAction = .refresh
    @State private var confirmUnblock = false
    @State private var openedSession: OpenedScreen?

    private var trimmedDraft: String {
        draft.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    private func isWaitingDecision(_ task: SwarmTask) -> Bool {
        task.isWaitingDecision
    }

    var body: some View {
        content
            .background(Theme.groupedBackground)
            .navigationTitle(taskKey)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    Button { Task { await refresh() } } label: {
                        Image(systemName: "arrow.clockwise")
                    }
                    .accessibilityLabel("Refresh task")
                }
            }
            .confirmationDialog("Unblock \(taskKey)?", isPresented: $confirmUnblock, titleVisibility: .visible) {
                Button("Unblock") { Task { await sendUnblock() } }
                Button("Cancel", role: .cancel) {}
            } message: {
                Text(
                    trimmedDraft.isEmpty
                        ? "The task goes back to Ready with no note."
                        : "The task goes back to Ready with your note."
                )
            }
            .fullScreenCover(item: $openedSession) { opened in
                SessionScreen(host: host, opened: opened)
                    .id(opened.id)
            }
            .task { await refresh() }
    }

    @ViewBuilder
    private var content: some View {
        if let thread {
            let task = thread.task
            VStack(spacing: 0) {
                List {
                    if isWaitingDecision(task) {
                        SwarmDecisionCallout(
                            task: task,
                            canControl: canControl,
                            busy: busy,
                            draft: $draft,
                            send: { answer in Task { await sendDecision(answer) } }
                        )
                        .listRowInsets(EdgeInsets(top: 8, leading: 16, bottom: 8, trailing: 16))
                        .listRowBackground(Color.clear)
                    }
                    if let error {
                        errorBanner(error)
                    }
                    taskSection(task)
                    Section("Messages (\(thread.messages.count))") {
                        if thread.messages.isEmpty {
                            Text("No messages yet.").foregroundStyle(Theme.textSecondary)
                        }
                        ForEach(thread.messages) { msg in
                            VStack(alignment: .leading, spacing: 4) {
                                HStack {
                                    Text(msg.author)
                                        .font(.caption.weight(.semibold))
                                        .foregroundStyle(Theme.textPrimary)
                                    Spacer()
                                    Text(msg.date, style: .relative)
                                        .font(.caption2)
                                        .foregroundStyle(Theme.textSecondary)
                                }
                                Text(msg.body)
                                    .font(.subheadline)
                                    .foregroundStyle(Theme.textPrimary)
                            }
                            .padding(.vertical, 2)
                        }
                    }
                }
                .refreshable { await refresh() }

                if !canControl {
                    InlineBanner(
                        text: "View only. Turn on Full control for this iPhone on the computer to reply.",
                        icon: "eye",
                        tone: .neutral
                    )
                    .padding(.horizontal, 12)
                    .padding(.vertical, 8)
                    .background(Theme.surface)
                } else if !isWaitingDecision(task) {
                    composerBar(for: task)
                }
            }
        } else if let error {
            ErrorStateView(
                title: "Couldn't load this task",
                message: error,
                retry: { Task { await refresh() } }
            )
        } else {
            LoadingStateView(title: "Loading task…")
        }
    }

    private func errorBanner(_ message: String) -> some View {
        InlineBanner(
            text: message,
            icon: "exclamationmark.triangle.fill",
            tone: .danger,
            actionTitle: "Retry",
            action: { Task { await run(retry) } }
        )
        .listRowInsets(EdgeInsets(top: 6, leading: 16, bottom: 6, trailing: 16))
        .listRowBackground(Color.clear)
    }

    @ViewBuilder
    private func taskSection(_ task: SwarmTask) -> some View {
        Section("Task") {
            HStack {
                StatusBadge(
                    text: SwarmStateText.task(task.state),
                    icon: SwarmStateText.icon(task.state),
                    tone: SwarmStateText.tone(task.state)
                )
                StatusBadge(text: task.role, icon: "person.fill", tone: .info)
                if let wt = task.worktreeName {
                    Text(wt).font(.caption).foregroundStyle(Theme.textSecondary)
                }
            }
            Text(task.brief)
                .font(.body)
                .foregroundStyle(Theme.textPrimary)
            if !isWaitingDecision(task), let reason = task.blockReason {
                Label(reason, systemImage: "pause.circle")
                    .font(.subheadline)
                    .foregroundStyle(Theme.warning)
            }
            if !task.needs.isEmpty {
                Text("Waits for: \(task.needs.joined(separator: ", "))")
                    .font(.caption)
                    .foregroundStyle(Theme.textSecondary)
            }
            if let actor = task.claimedBy {
                Text("Worked on by \(actor)")
                    .font(.caption)
                    .foregroundStyle(Theme.textSecondary)
            }
            if let note = task.resultNote {
                Text("Result: \(note)")
                    .font(.caption)
                    .foregroundStyle(Theme.textSecondary)
            }
            if let sid = task.sessionId,
               let session = host.hostsInfo?.sessions.first(where: { $0.id == sid }) {
                Button {
                    openedSession = OpenedScreen(session: session, control: canControl && !session.viewOnly)
                } label: {
                    Label("Open live terminal", systemImage: "terminal")
                        .frame(minHeight: Theme.tapTarget)
                }
            }
        }
    }

    @ViewBuilder
    private func composerBar(for task: SwarmTask) -> some View {
        VStack(spacing: 8) {
            Divider()
            HStack(alignment: .bottom, spacing: 8) {
                TextField(
                    task.state == "blocked"
                        ? "Reply, or add an optional note to unblock…"
                        : "Reply to this task…",
                    text: $draft,
                    axis: .vertical
                )
                .lineLimit(1...4)
                .textFieldStyle(.roundedBorder)

                if task.state == "blocked" {
                    Button("Unblock") { confirmUnblock = true }
                        .buttonStyle(SecondaryButtonStyle())
                        .disabled(busy)
                }
                Button {
                    Task { await run(.post) }
                } label: {
                    Image(systemName: "paperplane.fill")
                }
                .buttonStyle(PrimaryButtonStyle())
                .accessibilityLabel("Send reply")
                .disabled(busy || trimmedDraft.isEmpty)
            }
            .padding(.horizontal, 12)
            .padding(.bottom, 10)
        }
        .background(Theme.surface)
    }

    private func run(_ action: SwarmTaskAction) async {
        switch action {
        case .refresh: await refresh()
        case let .decide(answer): await sendDecision(answer)
        case .unblock: await sendUnblock()
        case .post: await sendPost()
        }
    }

    private func fail(_ action: SwarmTaskAction, _ error: Error, _ spoken: String) {
        retry = action
        self.error = error.localizedDescription
        Announce.say(spoken)
    }

    private func refresh() async {
        do {
            thread = try await host.loadSwarmThread(board: boardId, task: taskKey)
            error = nil
        } catch {
            fail(.refresh, error, "Couldn't load this task.")
        }
    }

    private func sendDecision(_ answer: String) async {
        let text = answer.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return }
        busy = true
        defer { busy = false }
        do {
            try await host.decideSwarmTask(board: boardId, task: taskKey, answer: text)
            draft = ""
            error = nil
            Announce.say("Answer sent.")
            await refresh()
            Task { await NowModel.shared.refresh(host) }
        } catch {
            fail(.decide(text), error, "Couldn't send your answer.")
        }
    }

    private func sendUnblock() async {
        let text = trimmedDraft
        busy = true
        defer { busy = false }
        do {
            try await host.unblockSwarmTask(
                board: boardId,
                task: taskKey,
                answer: text.isEmpty ? nil : text
            )
            draft = ""
            error = nil
            Announce.say("Task unblocked.")
            await refresh()
            Task { await NowModel.shared.refresh(host) }
        } catch {
            fail(.unblock, error, "Couldn't unblock the task.")
        }
    }

    private func sendPost() async {
        let text = trimmedDraft
        guard !text.isEmpty else { return }
        busy = true
        defer { busy = false }
        do {
            try await host.postSwarmComment(board: boardId, task: taskKey, text: text)
            draft = ""
            error = nil
            Announce.say("Reply sent.")
            await refresh()
        } catch {
            fail(.post, error, "Couldn't send your reply.")
        }
    }
}

/// The last task action, kept so Retry repeats what failed.
private enum SwarmTaskAction {
    case refresh
    case decide(String)
    case unblock
    case post
}

/// A swarm board, or one of its tasks, opened from a notification tap by id.
/// The task screen learns Full control from the board snapshot; the daemon
/// still checks scope for every write.
struct SwarmRouteScreen: View {
    @ObservedObject var host: HostClient
    let route: SwarmRoute
    @Environment(\.dismiss) private var dismiss
    @State private var canControl: Bool?

    var body: some View {
        NavigationStack {
            Group {
                if let task = route.task {
                    if let canControl {
                        SwarmTaskThreadScreen(host: host, boardId: route.board, taskKey: task, canControl: canControl)
                    } else {
                        LoadingStateView(title: "Loading swarm…")
                    }
                } else {
                    SwarmBoardScreen(host: host, boardId: route.board, title: "Swarm")
                }
            }
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Done") { dismiss() }
                }
            }
        }
        .task(id: route) {
            guard route.task != nil else { return }
            let detail = try? await host.loadSwarmBoard(route.board)
            canControl = detail?.canControl ?? false
        }
    }
}
