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
                }
            }
        }
    }
}

private struct SwarmBoardListView: View {
    @ObservedObject var host: HostClient
    @EnvironmentObject private var hosts: HostsModel
    @State private var boards: [SwarmBoardSummary] = []
    @State private var loading = false
    @State private var error: String?

    var body: some View {
        List {
            StatusRow(status: host.status, name: host.name, reconnect: { host.connect() })
                .listRowInsets(EdgeInsets(top: 6, leading: 16, bottom: 6, trailing: 16))
            if !host.swarmAccess {
                Section {
                    Label(
                        "Enable iPhone terminal access on your computer (View or Full control scope) to inspect Swarm boards.",
                        systemImage: "lock.shield"
                    )
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
                }
            } else {
                if let error {
                    Section {
                        Text(error).foregroundStyle(.red).font(.footnote)
                    }
                }
                if boards.isEmpty && !loading {
                    Section {
                        Text("No Agent Swarm boards on \(host.name). Start a swarm on desktop to track it here.")
                            .foregroundStyle(.secondary)
                    }
                } else {
                    Section("Boards") {
                        ForEach(boards) { board in
                            NavigationLink {
                                SwarmBoardScreen(host: host, boardId: board.id, title: board.name)
                            } label: {
                                SwarmBoardRow(board: board)
                            }
                        }
                    }
                }
            }
        }
        .navigationTitle("Swarms")
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Button { Task { await refresh() } } label: {
                    Image(systemName: "arrow.clockwise")
                }
                .disabled(!host.swarmAccess || loading)
            }
        }
        .refreshable { await refresh() }
        .task(id: "\(host.id)-\(host.status == .online)-\(host.swarmAccess)") {
            if host.status == .online && host.swarmAccess {
                await refresh()
            }
        }
    }

    private func refresh() async {
        guard host.swarmAccess else { return }
        loading = true
        defer { loading = false }
        do {
            boards = try await host.loadSwarmBoards()
            error = nil
        } catch {
            self.error = error.localizedDescription
        }
    }
}

private struct SwarmBoardRow: View {
    let board: SwarmBoardSummary

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Text(board.name).font(.headline)
                Spacer()
                StatusBadge(
                    text: board.isRunning ? "Running" : "Stopped",
                    tone: board.isRunning ? .success : .neutral
                )
            }
            if board.decisionsWaiting > 0 {
                Label(
                    "\(board.decisionsWaiting) owner decision\(board.decisionsWaiting == 1 ? "" : "s") waiting",
                    systemImage: "exclamationmark.bubble.fill"
                )
                .font(.caption.weight(.semibold))
                .foregroundStyle(.orange)
            }
            Text("Ready \(board.ready) · Claimed \(board.claimed) · Blocked \(board.blocked) · Done \(board.done) · Failed \(board.failed)")
                .font(.caption)
                .foregroundStyle(.secondary)
        }
        .padding(.vertical, 4)
    }
}

private enum SwarmFilter: String, CaseIterable, Identifiable {
    case decisions = "Decisions"
    case active = "Active"
    case blocked = "Blocked"
    case done = "Done"
    case failed = "Failed"
    var id: String { rawValue }
}

private struct SwarmBoardScreen: View {
    @ObservedObject var host: HostClient
    let boardId: String
    let title: String

    @State private var detail: SwarmBoardDetail?
    @State private var filter: SwarmFilter = .active
    @State private var confirmStop = false
    @State private var error: String?

    private var filteredTasks: [SwarmTask] {
        guard let tasks = detail?.tasks else { return [] }
        switch filter {
        case .decisions:
            return tasks.filter { $0.isDecision && $0.state == "blocked" }
        case .active:
            return tasks.filter { $0.state == "claimed" || $0.state == "ready" }
        case .blocked:
            return tasks.filter { $0.state == "blocked" }
        case .done:
            return tasks.filter { $0.state == "done" }
        case .failed:
            return tasks.filter { $0.state == "failed" }
        }
    }

    var body: some View {
        VStack(spacing: 0) {
            Picker("Filter", selection: $filter) {
                ForEach(SwarmFilter.allCases) { Text($0.rawValue).tag($0) }
            }
            .pickerStyle(.segmented)
            .padding(.horizontal, 12)
            .padding(.vertical, 8)

            List {
                if let detail {
                    Section {
                        Text(detail.goal).font(.subheadline)
                        HStack {
                            StatusBadge(
                                text: detail.isRunning ? "Running" : detail.status,
                                tone: detail.isRunning ? .success : .neutral
                            )
                            Text("Pool max \(detail.maxWorkers)")
                                .font(.caption)
                                .foregroundStyle(.secondary)
                            if detail.autoWorktree {
                                Text("· Worktrees")
                                    .font(.caption)
                                    .foregroundStyle(.secondary)
                            }
                        }
                    }
                }
                if let error {
                    Section { Text(error).foregroundStyle(.red).font(.footnote) }
                }
                Section("\(filter.rawValue) (\(filteredTasks.count))") {
                    if filteredTasks.isEmpty {
                        Text("No tasks in \(filter.rawValue).").foregroundStyle(.secondary)
                    } else {
                        ForEach(filteredTasks) { task in
                            NavigationLink {
                                SwarmTaskThreadScreen(
                                    host: host,
                                    boardId: boardId,
                                    taskKey: task.key,
                                    canControl: detail?.canControl ?? false
                                )
                            } label: {
                                SwarmTaskRow(task: task)
                            }
                        }
                    }
                }
            }
        }
        .navigationTitle(detail?.name ?? title)
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItemGroup(placement: .topBarTrailing) {
                if detail?.isRunning == true && detail?.canControl == true {
                    Button(role: .destructive) { confirmStop = true } label: {
                        Image(systemName: "stop.circle")
                    }
                }
                Button { Task { await load() } } label: {
                    Image(systemName: "arrow.clockwise")
                }
            }
        }
        .confirmationDialog("Stop this swarm pool?", isPresented: $confirmStop, titleVisibility: .visible) {
            Button("Stop Swarm", role: .destructive) {
                Task { await stopSwarm() }
            }
        } message: {
            Text("No new workers will start. Open terminals stay untouched.")
        }
        .refreshable { await load() }
        .task { await load() }
    }

    private func load() async {
        do {
            let loaded = try await host.loadSwarmBoard(boardId)
            detail = loaded
            error = nil
            if loaded.tasks.contains(where: { $0.isDecision && $0.state == "blocked" }) {
                filter = .decisions
            }
        } catch {
            self.error = error.localizedDescription
        }
    }

    private func stopSwarm() async {
        do {
            try await host.stopSwarmBoard(boardId)
            await load()
        } catch {
            self.error = error.localizedDescription
        }
    }
}

private struct SwarmTaskRow: View {
    let task: SwarmTask

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack {
                Text(task.key).font(.headline)
                StatusBadge(text: task.role, tone: task.isDecision ? .warning : .info)
                Spacer()
                Text(task.state).font(.caption).foregroundStyle(.secondary)
            }
            Text(task.brief)
                .font(.subheadline)
                .lineLimit(2)
                .foregroundStyle(.secondary)
            if let actor = task.claimedBy {
                Text("Claimed by \(actor)")
                    .font(.caption)
                    .foregroundStyle(.blue)
            }
            if let reason = task.blockReason {
                Text(reason)
                    .font(.caption)
                    .foregroundStyle(.orange)
                    .lineLimit(2)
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
    @State private var openedSession: OpenedScreen?

    var body: some View {
        VStack(spacing: 0) {
            List {
                if let task = thread?.task {
                    Section("Task") {
                        HStack {
                            StatusBadge(text: task.state, tone: stateTone(task.state))
                            StatusBadge(text: task.role, tone: .info)
                            if let wt = task.worktreeName {
                                Text(wt).font(.caption).foregroundStyle(.secondary)
                            }
                        }
                        Text(task.brief).font(.body)
                        if !task.needs.isEmpty {
                            Text("Needs: \(task.needs.joined(separator: ", "))")
                                .font(.caption)
                                .foregroundStyle(.secondary)
                        }
                        if let note = task.resultNote {
                            Text("Result: \(note)").font(.caption).foregroundStyle(.secondary)
                        }
                        if let sid = task.sessionId,
                           let session = host.hostsInfo?.sessions.first(where: { $0.id == sid }) {
                            Button {
                                openedSession = OpenedScreen(session: session, control: canControl && !session.viewOnly)
                            } label: {
                                Label("Open Live Terminal", systemImage: "terminal")
                            }
                        }
                    }
                }
                if let error {
                    Section { Text(error).foregroundStyle(.red).font(.footnote) }
                }
                Section("Thread (\(thread?.messages.count ?? 0))") {
                    ForEach(thread?.messages ?? []) { msg in
                        VStack(alignment: .leading, spacing: 4) {
                            HStack {
                                Text(msg.author).font(.caption.weight(.semibold))
                                Spacer()
                                Text(msg.date, style: .relative)
                                    .font(.caption2)
                                    .foregroundStyle(.secondary)
                            }
                            Text(msg.body).font(.subheadline)
                        }
                        .padding(.vertical, 2)
                    }
                }
            }

            if canControl, let task = thread?.task {
                composerBar(for: task)
            }
        }
        .navigationTitle(taskKey)
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Button { Task { await refresh() } } label: {
                    Image(systemName: "arrow.clockwise")
                }
            }
        }
        .fullScreenCover(item: $openedSession) { opened in
            SessionScreen(host: host, opened: opened)
        }
        .refreshable { await refresh() }
        .task { await refresh() }
    }

    @ViewBuilder
    private func composerBar(for task: SwarmTask) -> some View {
        VStack(spacing: 8) {
            Divider()
            HStack(alignment: .bottom, spacing: 8) {
                TextField(
                    task.isDecision && task.state == "blocked"
                        ? "Enter owner decision…"
                        : "Reply or unblock as owner…",
                    text: $draft,
                    axis: .vertical
                )
                .lineLimit(1...4)
                .textFieldStyle(.roundedBorder)

                if task.isDecision && task.state == "blocked" {
                    Button("Approve") { Task { await sendDecision() } }
                        .buttonStyle(.borderedProminent)
                        .tint(.orange)
                        .disabled(busy || draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                } else {
                    if task.state == "blocked" {
                        Button("Unblock") { Task { await sendUnblock() } }
                            .buttonStyle(.bordered)
                            .disabled(busy)
                    }
                    Button("Post") { Task { await sendPost() } }
                        .buttonStyle(.borderedProminent)
                        .disabled(busy || draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                }
            }
            .padding(.horizontal, 12)
            .padding(.bottom, 10)
        }
        .background(Color(uiColor: .systemBackground))
    }

    private func stateTone(_ state: String) -> Tone {
        switch state {
        case "done": return .success
        case "failed": return .danger
        case "blocked": return .warning
        case "claimed": return .info
        default: return .neutral
        }
    }

    private func refresh() async {
        do {
            thread = try await host.loadSwarmThread(board: boardId, task: taskKey)
            error = nil
        } catch {
            self.error = error.localizedDescription
        }
    }

    private func sendDecision() async {
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return }
        busy = true
        defer { busy = false }
        do {
            try await host.decideSwarmTask(board: boardId, task: taskKey, answer: text)
            draft = ""
            await refresh()
        } catch {
            self.error = error.localizedDescription
        }
    }

    private func sendUnblock() async {
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        busy = true
        defer { busy = false }
        do {
            try await host.unblockSwarmTask(
                board: boardId,
                task: taskKey,
                answer: text.isEmpty ? nil : text
            )
            draft = ""
            await refresh()
        } catch {
            self.error = error.localizedDescription
        }
    }

    private func sendPost() async {
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return }
        busy = true
        defer { busy = false }
        do {
            try await host.postSwarmComment(board: boardId, task: taskKey, text: text)
            draft = ""
            await refresh()
        } catch {
            self.error = error.localizedDescription
        }
    }
}
