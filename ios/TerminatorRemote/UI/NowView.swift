import SwiftUI
import UIKit

/// What a metric tap shows.
enum NowFilter: String, Hashable {
    case working
    case needsYou
    case done
}

/// The Now tab: one home for every paired computer. Needs-you cards first
/// (every waiting agent, one row each), then swarm boards, working
/// sessions and the remaining notices under Earlier.
struct NowView: View {
    @EnvironmentObject private var hosts: HostsModel
    @EnvironmentObject private var links: LinkCoordinator
    @EnvironmentObject private var now: NowModel
    @Environment(\.scenePhase) private var scenePhase
    @StateObject private var push = PushStatusModel()
    @State private var replying: InboxItem?
    @State private var showSettings = false
    @State private var actionError: String?
    @State private var query = ""
    @State private var filter: NowFilter?
    @State private var visible = false
    @State private var dismissedBoards: Set<String> = []

    private var trimmedQuery: String {
        query.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    // MARK: Content

    private func matching(_ items: [InboxItem]) -> [InboxItem] {
        guard !trimmedQuery.isEmpty else { return items }
        return items.filter { item in
            let notice = item.notice
            return matches([
                AgentName.display(notice.agent),
                notice.project,
                notice.state,
                NoticeStateText.text(notice.state),
                computerName(item.host),
                notice.text ?? "",
                notice.permission?.tool ?? "",
                notice.permission?.summary ?? "",
            ])
        }
    }

    private var needsYou: [InboxItem] {
        guard filter == nil || filter == .needsYou else { return [] }
        return matching(hosts.needsYou)
    }

    private var earlier: [InboxItem] {
        guard filter == nil || filter == .done else { return [] }
        let shown = Set(hosts.needsYou.map(\.id))
        return matching(hosts.inbox).filter { item in
            guard !shown.contains(item.id) else { return false }
            if filter == .done { return NoticeStateText.isDone(item.notice.state) }
            return true
        }
    }

    private var waiting: [NowSession] {
        guard filter == nil || filter == .needsYou else { return [] }
        return now.waiting.filter(sessionMatches)
    }

    private var working: [NowSession] {
        guard filter == nil || filter == .working else { return [] }
        return now.working.filter(sessionMatches)
    }

    private var activeBoards: [NowBoard] {
        now.boards.filter { board in
            guard board.isActive, boardMatches(board) else { return false }
            switch filter {
            case nil: return true
            case .needsYou: return board.board.decisionsWaiting > 0
            case .working: return board.board.isRunning
            case .done: return false
            }
        }
    }

    private var earlierBoards: [NowBoard] {
        guard filter == nil else { return [] }
        return NowBoardFilter.earlier(now.boards, hidden: dismissedBoards)
            .filter(boardMatches)
    }

    private var isEmpty: Bool {
        needsYou.isEmpty && waiting.isEmpty && activeBoards.isEmpty
            && working.isEmpty && earlier.isEmpty && earlierBoards.isEmpty
    }

    private var banners: [HostClient] {
        hosts.hosts.filter { host in
            host.pairing.blocked != nil || (host.status != .online && host.status != .idle)
        }
    }

    private var isLoadingFirst: Bool {
        hosts.hosts.contains { host in
            host.status == .online && (!host.hasLoadedNotices || !now.loaded.contains(host.id))
        }
    }

    private var allOffline: Bool {
        !hosts.hosts.isEmpty && hosts.hosts.allSatisfy { host in
            switch host.status {
            case .online, .connecting, .waitingForComputer: return false
            case .idle, .offline, .locked: return host.pairing.blocked == nil
            }
        }
    }

    // MARK: Body

    var body: some View {
        NavigationStack {
            List {
                statusSections
                Section {
                    NowMetricStrip(counts: now.counts, filter: $filter)
                        .listRowInsets(EdgeInsets(top: 4, leading: 12, bottom: 4, trailing: 12))
                        .listRowBackground(Color.clear)
                }
                .listSectionSpacing(.compact)
                if !needsYou.isEmpty || !waiting.isEmpty {
                    Section {
                        ForEach(needsYou) { item in
                            noticeRow(item)
                                .listRowBackground(SeverityBackground(tone: .warning))
                        }
                        ForEach(waiting) { item in
                            sessionRow(item)
                                .listRowBackground(SeverityBackground(tone: .warning))
                        }
                    } header: {
                        SectionHeader(title: "Needs you", count: needsYou.count + waiting.count)
                    }
                }
                if !activeBoards.isEmpty {
                    Section {
                        ForEach(activeBoards) { board in
                            boardRow(board)
                                .listRowBackground(
                                    SeverityBackground(tone: board.board.decisionsWaiting > 0 ? .warning : nil)
                                )
                        }
                    } header: {
                        SectionHeader(title: "Swarms", count: activeBoards.count)
                    }
                }
                if !working.isEmpty {
                    Section {
                        ForEach(working) { item in
                            sessionRow(item)
                        }
                    } header: {
                        SectionHeader(title: "Working", count: working.count)
                    }
                }
                if !earlier.isEmpty || !earlierBoards.isEmpty {
                    Section {
                        ForEach(earlier) { item in
                            noticeRow(item)
                        }
                        ForEach(earlierBoards) { board in
                            boardRow(board, dismissible: true)
                        }
                    } header: {
                        SectionHeader(
                            title: filter == .done ? "Done" : "Earlier",
                            count: earlier.count + earlierBoards.count
                        )
                    }
                }
                if isEmpty {
                    emptySection
                }
            }
            .listStyle(.insetGrouped)
            .refreshable {
                await hosts.refreshAll()
                await now.refreshAll()
            }
            .searchable(
                text: $query,
                placement: .navigationBarDrawer(displayMode: .always),
                prompt: "Search"
            )
            .navigationTitle("Now")
            .navigationDestination(for: InboxItem.self) { item in
                InboxNoticeDestination(item: item)
            }
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    Button { showSettings = true } label: {
                        Image(systemName: "gearshape")
                            .frame(minWidth: Theme.tapTarget, minHeight: Theme.tapTarget)
                    }
                    .accessibilityLabel("Settings")
                }
            }
            .sheet(item: $replying) { item in
                if let host = hosts.host(item.host) {
                    ReplySheet(notice: item.notice)
                        .environmentObject(host)
                }
            }
            .sheet(isPresented: $showSettings) {
                SettingsView()
                    .environmentObject(hosts)
                    .environmentObject(links)
            }
            .onChange(of: hosts.inboxNotice) { _, message in
                if let message { Announce.say(message) }
            }
            .sensoryFeedback(.impact(weight: .light), trigger: now.counts.needsYou) { old, new in
                visible && scenePhase == .active && new > old
            }
            .onAppear {
                visible = true
                syncDismissedBoards(now.boards)
            }
            .onChange(of: now.boards) { _, boards in
                syncDismissedBoards(boards)
            }
            .onDisappear { visible = false }
            .task { await push.refresh() }
            .onChange(of: showSettings) { _, open in
                if !open { Task { await push.refresh() } }
            }
            .onChange(of: scenePhase) { _, phase in
                if phase == .active { Task { await push.refresh() } }
            }
            .onChange(of: filter) { _, selected in
                Announce.say(selected.map { "Showing \(NowMetricStrip.title($0)) only." } ?? "Showing everything.")
            }
        }
    }

    @ViewBuilder private var statusSections: some View {
        if let message = hosts.inboxNotice {
            Section {
                InlineBanner(
                    text: message,
                    icon: "bell.slash.fill",
                    tone: .warning,
                    dismiss: { hosts.inboxNotice = nil }
                )
                .listRowInsets(EdgeInsets(top: 6, leading: 12, bottom: 6, trailing: 12))
                .listRowBackground(Color.clear)
            }
        }
        if let actionError {
            Section {
                InlineBanner(
                    text: actionError,
                    icon: "exclamationmark.triangle.fill",
                    tone: .danger,
                    dismiss: { self.actionError = nil }
                )
                .listRowInsets(EdgeInsets(top: 6, leading: 12, bottom: 6, trailing: 12))
                .listRowBackground(Color.clear)
            }
        }
        if let banner = push.banner {
            Section {
                InlineBanner(
                    text: banner.text,
                    icon: banner.icon,
                    tone: banner.tone,
                    actionTitle: banner.actionTitle,
                    action: banner.action
                )
                .listRowInsets(EdgeInsets(top: 6, leading: 12, bottom: 6, trailing: 12))
                .listRowBackground(Color.clear)
            }
        }
        if !banners.isEmpty {
            Section {
                ForEach(banners) { host in
                    HostStatusRow(host: host)
                }
            } header: {
                SectionHeader(title: "Computers")
            }
        }
        let failing = hosts.hosts.filter { now.errors[$0.id] != nil }
        if !failing.isEmpty {
            Section {
                ForEach(failing) { host in
                    InlineBanner(
                        text: "\(host.name): \(now.errors[host.id] ?? "")",
                        icon: "exclamationmark.triangle.fill",
                        tone: .warning,
                        actionTitle: "Retry",
                        action: { Task { await now.refresh(host) } }
                    )
                    .listRowInsets(EdgeInsets(top: 6, leading: 12, bottom: 6, trailing: 12))
                    .listRowBackground(Color.clear)
                }
            }
        }
    }

    private var emptySection: some View {
        Section {
            if isLoadingFirst && trimmedQuery.isEmpty && filter == nil {
                HStack(spacing: 10) {
                    ProgressView()
                    Text("Loading…")
                        .font(.subheadline)
                        .foregroundStyle(Theme.textSecondary)
                }
                .padding(.vertical, 12)
                .listRowBackground(Color.clear)
            } else if allOffline && hosts.inbox.isEmpty {
                EmptyStateView(
                    icon: "wifi.slash",
                    title: "No connection",
                    message: "Agents and notices show after a computer connects.",
                    actionTitle: "Try again",
                    action: { hosts.connectAll() }
                )
                .listRowBackground(Color.clear)
            } else if !trimmedQuery.isEmpty {
                EmptyStateView(
                    icon: "magnifyingglass",
                    title: "No matches",
                    message: "Nothing matches “\(trimmedQuery)”.",
                    actionTitle: "Clear search",
                    action: { query = "" }
                )
                .listRowBackground(Color.clear)
            } else if let filter {
                EmptyStateView(
                    icon: NowMetricStrip.icon(filter),
                    title: "Nothing here",
                    message: NowMetricStrip.emptyText(filter),
                    actionTitle: "Show everything",
                    action: { self.filter = nil }
                )
                .listRowBackground(Color.clear)
            } else {
                EmptyStateView(
                    icon: "checkmark.circle",
                    title: "All quiet",
                    message: "Working agents, swarms and notices appear here.",
                    actionTitle: "Refresh",
                    action: {
                        Task {
                            await hosts.refreshAll()
                            await now.refreshAll()
                        }
                    }
                )
                .listRowBackground(Color.clear)
            }
        }
        .listRowSeparator(.hidden)
    }

    // MARK: Rows

    @ViewBuilder
    private func noticeRow(_ item: InboxItem) -> some View {
        if let host = hosts.host(item.host) {
            NoticeListRow(
                item: item,
                host: host,
                computer: computerTag(host),
                reply: { replying = item },
                act: act
            )
        }
    }

    @ViewBuilder
    private func sessionRow(_ item: NowSession) -> some View {
        if let host = hosts.host(item.host) {
            Button {
                hosts.presentedSession = PresentedSession(
                    host: host,
                    screen: OpenedScreen(session: item.session, control: host.canControl)
                )
            } label: {
                NowSessionRow(item: item, computer: computerTag(host))
            }
            .buttonStyle(PressableButtonStyle())
            .contextMenu {
                Button {
                    LocalPasteboard.string = item.session.label
                    Announce.say("Session label copied.")
                } label: {
                    Label("Copy label", systemImage: "doc.on.doc")
                }
            }
        }
    }

    @ViewBuilder
    private func boardRow(_ item: NowBoard, dismissible: Bool = false) -> some View {
        if let host = hosts.host(item.host) {
            let row = NavigationLink {
                SwarmBoardScreen(host: host, boardId: item.board.id, title: item.board.name)
            } label: {
                NowBoardRow(item: item, computer: computerTag(host))
            }
            if dismissible {
                row.swipeActions(edge: .trailing, allowsFullSwipe: false) {
                    Button(role: .destructive) {
                        dismissedBoards = DismissedSwarms().hide(item.id)
                        Announce.say("Swarm dismissed.")
                    } label: {
                        Label("Dismiss", systemImage: "trash")
                    }
                }
            } else {
                row
            }
        }
    }

    private func syncDismissedBoards(_ boards: [NowBoard]) {
        let listed = Set(boards.map(\.id))
        let active = Set(boards.filter(\.isActive).map(\.id))
        let kept = DismissedSwarms().sync(listed: listed, active: active)
        if kept != dismissedBoards { dismissedBoards = kept }
    }

    // MARK: Helpers

    private func matches(_ fields: [String]) -> Bool {
        fields.contains { $0.localizedCaseInsensitiveContains(trimmedQuery) }
    }

    private func sessionMatches(_ item: NowSession) -> Bool {
        trimmedQuery.isEmpty || matches([
            item.session.label,
            item.projectName,
            AgentName.display(item.session.agent ?? ""),
            item.session.activity ?? "",
            computerName(item.host),
        ])
    }

    private func boardMatches(_ item: NowBoard) -> Bool {
        trimmedQuery.isEmpty || matches([item.board.name, "swarm", computerName(item.host)])
    }

    private func computerName(_ id: String) -> String {
        hosts.host(id)?.name ?? ""
    }

    /// The computer name, only when more than one is paired.
    private func computerTag(_ host: HostClient) -> String? {
        hosts.hosts.count > 1 ? host.name : nil
    }

    private func act(_ work: @escaping () async throws -> Void) {
        Task {
            do {
                try await work()
                actionError = nil
            } catch {
                actionError = RemoteError.describe(error)
                Announce.say(actionError ?? "")
            }
        }
    }
}

extension NoticeStateText {
    static func isDone(_ state: String) -> Bool {
        state == "completed" || state == "done"
    }
}

// MARK: - Metric strip

/// Working · Needs you · Done today. Each metric filters the list; tapping
/// the selected one again shows everything.
struct NowMetricStrip: View {
    let counts: NowCounts
    @Binding var filter: NowFilter?

    var body: some View {
        HStack(spacing: Theme.Spacing.small) {
            metric(.working, value: "\(counts.working)")
            metric(.needsYou, value: "\(counts.needsYou)")
            metric(.done, value: counts.doneToday.map(String.init) ?? "—")
        }
    }

    private func metric(_ kind: NowFilter, value: String) -> some View {
        let selected = filter == kind
        let tone = Self.tone(kind)
        return Button {
            filter = selected ? nil : kind
        } label: {
            VStack(alignment: .leading, spacing: 2) {
                Text(value)
                    .font(.title2.weight(.bold).monospacedDigit())
                    .foregroundStyle(Theme.textPrimary)
                    .lineLimit(1)
                    .minimumScaleFactor(0.7)
                Label(Self.title(kind), systemImage: Self.icon(kind))
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(tone.foreground)
                    .lineLimit(2)
            }
            .padding(10)
            .frame(maxWidth: .infinity, minHeight: Theme.tapTarget, alignment: .leading)
            .background(
                selected ? tone.background : Theme.surface,
                in: RoundedRectangle(cornerRadius: Theme.Radius.small, style: .continuous)
            )
            .overlay(
                RoundedRectangle(cornerRadius: Theme.Radius.small, style: .continuous)
                    .strokeBorder(selected ? tone.foreground : Theme.cardBorder, lineWidth: selected ? 2 : 1)
            )
            .contentShape(Rectangle())
        }
        .buttonStyle(PressableButtonStyle())
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Self.title(kind))
        .accessibilityValue(value == "—" ? "Not reported" : value)
        .accessibilityHint(selected ? "Shows everything." : "Shows only these items.")
        .accessibilityAddTraits(selected ? [.isButton, .isSelected] : .isButton)
    }

    static func title(_ kind: NowFilter) -> String {
        switch kind {
        case .working: return "Working"
        case .needsYou: return "Needs you"
        case .done: return "Done today"
        }
    }

    static func icon(_ kind: NowFilter) -> String {
        switch kind {
        case .working: return "play.circle.fill"
        case .needsYou: return "hand.raised.fill"
        case .done: return "checkmark.circle.fill"
        }
    }

    static func tone(_ kind: NowFilter) -> Tone {
        switch kind {
        case .working: return .info
        case .needsYou: return .warning
        case .done: return .success
        }
    }

    static func emptyText(_ kind: NowFilter) -> String {
        switch kind {
        case .working: return "No agent is working now."
        case .needsYou: return "Nothing needs your answer."
        case .done: return "No finished notices."
        }
    }
}

// MARK: - Rows

/// List row background with a leading severity stripe. The row itself also
/// shows an icon and a word, so the stripe is never the only signal.
struct SeverityBackground: View {
    let tone: Tone?

    var body: some View {
        Theme.surface
            .overlay(alignment: .leading) {
                if let tone {
                    Rectangle()
                        .fill(tone.foreground)
                        .frame(width: 4)
                        .accessibilityHidden(true)
                }
            }
    }
}

/// A small dot that pulses gently while an agent runs. Still when Reduce
/// Motion is on.
private struct PulseDot: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var dim = false

    var body: some View {
        Circle()
            .fill(Theme.info)
            .frame(width: 8, height: 8)
            .opacity(dim ? 0.35 : 1)
            .accessibilityHidden(true)
            .onAppear { start() }
            .onChange(of: reduceMotion) { _, _ in start() }
    }

    private func start() {
        if reduceMotion {
            var transaction = Transaction()
            transaction.disablesAnimations = true
            withTransaction(transaction) { dim = false }
        } else {
            withAnimation(.easeInOut(duration: 1.2).repeatForever(autoreverses: true)) { dim = true }
        }
    }
}

/// A waiting or working agent session.
private struct NowSessionRow: View {
    let item: NowSession
    let computer: String?

    private var badge: SessionBadge { SessionStatePresentation.badge(for: item.session) }
    private var running: Bool { item.session.agentState == "running" }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                Text(title)
                    .font(.headline)
                    .foregroundStyle(Theme.textPrimary)
                    .lineLimit(2)
                Spacer(minLength: 4)
                if item.updated != nil {
                    TimelineView(.everyMinute) { context in
                        Text(item.session.updatedAgo(now: context.date) ?? "")
                            .font(.caption)
                            .foregroundStyle(Theme.textSecondary)
                    }
                }
            }
            HStack(spacing: 6) {
                if running { PulseDot() }
                StatusBadge(text: badge.text, icon: badge.icon, tone: Tone(badge.tone))
                if let computer {
                    Text(computer)
                        .font(.caption)
                        .foregroundStyle(Theme.textSecondary)
                        .lineLimit(1)
                }
                Spacer(minLength: 0)
            }
            Text(item.projectName)
                .font(.subheadline)
                .foregroundStyle(Theme.textSecondary)
                .lineLimit(1)
            if let activity = item.session.activity, !activity.isEmpty {
                Label(activity, systemImage: "arrow.turn.down.right")
                    .font(.themeMono(.footnote))
                    .foregroundStyle(Theme.textPrimary)
                    .lineLimit(2)
            }
        }
        .padding(.vertical, 4)
        .frame(maxWidth: .infinity, minHeight: Theme.tapTarget, alignment: .leading)
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
        .accessibilityLabel(accessibilityText)
        .accessibilityHint("Opens the session.")
    }

    private var title: String {
        let agent = item.session.agent.map(AgentName.display) ?? ""
        if agent.isEmpty { return item.session.label }
        if item.session.label.isEmpty { return agent }
        return "\(agent) · \(item.session.label)"
    }

    private var accessibilityText: String {
        var parts = [title, badge.text]
        if let computer { parts.append(computer) }
        parts.append(item.projectName)
        if let ago = item.session.updatedAgo() { parts.append(ago == "now" ? "updated now" : "updated \(ago) ago") }
        if let activity = item.session.activity, !activity.isEmpty { parts.append(activity) }
        return parts.joined(separator: ", ")
    }
}

/// A swarm board: name, progress and waiting decisions.
private struct NowBoardRow: View {
    let item: NowBoard
    let computer: String?

    private var board: SwarmBoardSummary { item.board }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                Label(board.name, systemImage: "square.stack.3d.up")
                    .font(.headline)
                    .foregroundStyle(Theme.textPrimary)
                    .lineLimit(2)
                Spacer(minLength: 4)
                StatusBadge(
                    text: SwarmStateText.board(board.status),
                    icon: board.isRunning ? "play.circle.fill" : "stop.circle",
                    tone: board.isRunning ? .info : .neutral
                )
            }
            if board.isRunning && board.decisionsWaiting > 0 {
                StatusBadge(
                    text: board.decisionsWaiting == 1
                        ? "1 decision needs you"
                        : "\(board.decisionsWaiting) decisions need you",
                    icon: "hand.raised.fill",
                    tone: .warning
                )
            }
            SwarmProgressBar(done: board.done, total: item.total)
            HStack(spacing: 6) {
                Text("Working \(board.claimed) · Failed \(board.failed)")
                    .font(.caption)
                    .foregroundStyle(Theme.textSecondary)
                if let computer {
                    Text("· \(computer)")
                        .font(.caption)
                        .foregroundStyle(Theme.textSecondary)
                        .lineLimit(1)
                }
            }
        }
        .padding(.vertical, 4)
        .frame(minHeight: Theme.tapTarget, alignment: .leading)
        .accessibilityElement(children: .combine)
        .accessibilityLabel(accessibilityText)
        .accessibilityHint("Opens the swarm board.")
    }

    private var accessibilityText: String {
        var parts = ["Swarm \(board.name)", SwarmStateText.board(board.status)]
        if board.isRunning && board.decisionsWaiting > 0 {
            parts.append(
                board.decisionsWaiting == 1
                    ? "1 decision needs you"
                    : "\(board.decisionsWaiting) decisions need you"
            )
        }
        parts.append("Done \(board.done) of \(item.total)")
        if let computer { parts.append(computer) }
        return parts.joined(separator: ", ")
    }
}
