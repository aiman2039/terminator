import SwiftUI
import UIKit
import UserNotifications

/// The Agents inbox of every paired computer, tagged by computer.
struct NoticesView: View {
    @EnvironmentObject private var hosts: HostsModel
    @EnvironmentObject private var links: LinkCoordinator
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.scenePhase) private var scenePhase
    @State private var replying: InboxItem?
    @State private var showSettings = false
    @State private var actionError: String?
    @State private var query = ""
    @State private var pushEnabled = PushRegistration.enabled
    @State private var pushStatus: UNAuthorizationStatus = .notDetermined
    @State private var pushError: String?

    private var trimmedQuery: String {
        query.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    private var filtered: [InboxItem] {
        let all = hosts.inbox
        guard !trimmedQuery.isEmpty else { return all }
        return all.filter { item in
            let notice = item.notice
            let computer = hosts.host(item.host)?.name ?? ""
            let state = NoticeStateText.text(notice.state)
            let fields = [
                AgentName.display(notice.agent),
                notice.project,
                notice.state,
                state,
                computer,
                notice.text ?? "",
                notice.permission?.tool ?? "",
                notice.permission?.summary ?? "",
            ]
            return fields.contains { $0.localizedCaseInsensitiveContains(trimmedQuery) }
        }
    }

    private var needsInput: [InboxItem] {
        filtered.filter { item in
            guard let host = hosts.host(item.host) else { return false }
            return host.canAnswer(item.notice)
        }
    }

    private var otherItems: [InboxItem] {
        filtered.filter { item in
            guard let host = hosts.host(item.host) else { return true }
            return !host.canAnswer(item.notice)
        }
    }

    private var banners: [HostClient] {
        hosts.hosts.filter { host in
            host.pairing.blocked != nil || (host.status != .online && host.status != .idle)
        }
    }

    private var isLoadingFirstNotices: Bool {
        hosts.inbox.isEmpty && hosts.hosts.contains { host in
            host.status == .online && !host.hasLoadedNotices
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

    var body: some View {
        NavigationStack {
            List {
                if hosts.resolvingNotificationTap {
                    Section {
                        HStack(spacing: 10) {
                            ProgressView()
                            Text("Finding this notice…")
                                .font(.subheadline)
                                .foregroundStyle(Theme.textSecondary)
                        }
                        .padding(.vertical, 10)
                        .listRowBackground(Color.clear)
                    }
                }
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
                if let pushBanner {
                    Section {
                        InlineBanner(
                            text: pushBanner.text,
                            icon: pushBanner.icon,
                            tone: pushBanner.tone,
                            actionTitle: pushBanner.actionTitle,
                            action: pushBanner.action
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
                if !needsInput.isEmpty {
                    Section {
                        ForEach(needsInput) { item in
                            noticeRow(item, answerable: true)
                        }
                    } header: {
                        SectionHeader(title: "Needs input", count: needsInput.count)
                    }
                }
                if !otherItems.isEmpty {
                    Section {
                        ForEach(otherItems) { item in
                            noticeRow(item, answerable: false)
                        }
                    } header: {
                        SectionHeader(title: "Notices", count: otherItems.count)
                    }
                }
                if filtered.isEmpty {
                    Section {
                        if isLoadingFirstNotices {
                            HStack(spacing: 10) {
                                ProgressView()
                                Text("Loading notices…")
                                    .font(.subheadline)
                                    .foregroundStyle(Theme.textSecondary)
                            }
                            .padding(.vertical, 12)
                            .listRowBackground(Color.clear)
                        } else if allOffline && hosts.inbox.isEmpty {
                            EmptyStateView(
                                icon: "wifi.slash",
                                title: "No connection",
                                message: "Notices show after a computer connects.",
                                actionTitle: "Try again",
                                action: { hosts.connectAll() }
                            )
                            .listRowBackground(Color.clear)
                        } else {
                            EmptyStateView(
                                icon: "tray",
                                title: trimmedQuery.isEmpty ? "No notices" : "No matches",
                                message: trimmedQuery.isEmpty
                                    ? "New agent notices appear here."
                                    : "No notice matches “\(trimmedQuery)”.",
                                actionTitle: trimmedQuery.isEmpty ? "Refresh" : "Clear search",
                                action: {
                                    if trimmedQuery.isEmpty {
                                        Task { await hosts.refreshAll() }
                                    } else {
                                        query = ""
                                    }
                                }
                            )
                            .listRowBackground(Color.clear)
                        }
                    }
                    .listRowSeparator(.hidden)
                }
            }
            .listStyle(.insetGrouped)
            .refreshable { await hosts.refreshAll() }
            .searchable(
                text: $query,
                placement: .navigationBarDrawer(displayMode: .always),
                prompt: "Search notices"
            )
            .navigationTitle("Inbox")
            .navigationDestination(for: InboxItem.self) { item in
                InboxNoticeDestination(item: item)
            }
            .navigationDestination(item: $hosts.pendingRoute) { route in
                NotificationNoticeDestination(route: route)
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
            .task { await refreshPush() }
            .onChange(of: showSettings) { _, open in
                if !open { Task { await refreshPush() } }
            }
            .onChange(of: scenePhase) { _, phase in
                if phase == .active { Task { await refreshPush() } }
            }
        }
    }

    private struct PushBanner {
        let text: String
        let icon: String
        let tone: Tone
        let actionTitle: String?
        let action: (() -> Void)?
    }

    private var pushBanner: PushBanner? {
        if pushStatus == .denied {
            return PushBanner(
                text: "Notifications are off in iPhone Settings. Turn them on to get alerts when an agent is done or waits for permission.",
                icon: "bell.slash.fill",
                tone: .warning,
                actionTitle: "Open Settings",
                action: { PushRegistration.openSystemSettings() }
            )
        }
        if !pushEnabled {
            return PushBanner(
                text: "Notifications are off. Turn them on to get alerts when an agent is done or waits for permission.",
                icon: "bell.slash.fill",
                tone: .neutral,
                actionTitle: "Turn on",
                action: { Task { await enablePush() } }
            )
        }
        if let pushError {
            return PushBanner(
                text: "Push registration failed: \(pushError)",
                icon: "exclamationmark.triangle.fill",
                tone: .warning,
                actionTitle: "Retry",
                action: {
                    PushRegistration.recordRegistrationSuccess()
                    UIApplication.shared.registerForRemoteNotifications()
                    Task { await refreshPush() }
                }
            )
        }
        return nil
    }

    private func refreshPush() async {
        pushEnabled = PushRegistration.enabled
        pushStatus = await PushRegistration.authorizationStatus()
        pushError = PushRegistration.registrationError
    }

    private func enablePush() async {
        let granted = await PushRegistration.enable()
        if !granted {
            pushError = "Notifications were not allowed. Open Settings and turn on Notifications for Terminator Remote."
        }
        await refreshPush()
    }

    @ViewBuilder
    private func noticeRow(_ item: InboxItem, answerable: Bool) -> some View {
        if let host = hosts.host(item.host) {
            NavigationLink(value: item) {
                NoticeRow(
                    notice: item.notice,
                    answerable: host.canAnswer(item.notice),
                    computer: computerTag(host),
                    room: host.id
                )
            }
            .swipeActions(edge: .trailing, allowsFullSwipe: false) {
                Button(role: .destructive) {
                    act { try await host.dismiss(item.notice) }
                } label: {
                    Label("Dismiss", systemImage: "trash")
                }
                Button {
                    act { try await host.snooze(item.notice, minutes: 15) }
                } label: {
                    Label("Snooze 15 min", systemImage: "clock")
                }
                .tint(Theme.warning)
            }
            .swipeActions(edge: .leading, allowsFullSwipe: false) {
                Button {
                    replying = item
                } label: {
                    Label("Reply", systemImage: "arrowshape.turn.up.left")
                }
                .tint(Theme.accent)
            }
            .contextMenu {
                Button {
                    hosts.pendingRoute = NoticeRoute(hostId: item.host, noticeId: item.notice.id)
                } label: {
                    Label(
                        answerable ? "Review permission" : "Review screen",
                        systemImage: answerable ? "hand.raised" : "rectangle.dashed"
                    )
                }
                Button {
                    replying = item
                } label: {
                    Label("Reply", systemImage: "arrowshape.turn.up.left")
                }
                Button {
                    act { try await host.snooze(item.notice, minutes: 15) }
                } label: {
                    Label("Snooze 15 min", systemImage: "clock")
                }
                Button {
                    act { try await host.snooze(item.notice, minutes: 60) }
                } label: {
                    Label("Snooze 1 hour", systemImage: "clock.badge")
                }
                Divider()
                Button(role: .destructive) {
                    act { try await host.dismiss(item.notice) }
                } label: {
                    Label("Dismiss", systemImage: "trash")
                }
                Button {
                    let summary = "\(AgentName.display(item.notice.agent)) · \(item.notice.project) · \(NoticeStateText.text(item.notice.state))"
                    UIPasteboard.general.string = summary
                    Announce.say("Notice summary copied.")
                } label: {
                    Label("Copy summary", systemImage: "doc.on.doc")
                }
            }
        }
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

/// Status of one computer in the inbox: a blocked row or a compact offline banner.
private struct HostStatusRow: View {
    @ObservedObject var host: HostClient

    var body: some View {
        if let block = host.pairing.blocked {
            NavigationLink {
                BlockedView(host: host, block: block)
            } label: {
                HStack(spacing: 10) {
                    Image(systemName: "exclamationmark.octagon.fill")
                        .foregroundStyle(Theme.danger)
                        .accessibilityHidden(true)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(host.name)
                            .font(.subheadline.weight(.semibold))
                        Text(block.title)
                            .font(.caption)
                            .foregroundStyle(Theme.textSecondary)
                    }
                    Spacer()
                    StatusBadge(text: "Stopped", icon: "lock.fill", tone: .danger)
                }
                .frame(minHeight: Theme.tapTarget)
                .accessibilityElement(children: .combine)
            }
        } else {
            ConnectionBanner(status: host.status, name: host.name, reconnect: { host.connect() })
                .listRowInsets(EdgeInsets(top: 6, leading: 12, bottom: 6, trailing: 12))
                .listRowBackground(Color.clear)
        }
    }
}

/// A row from the list: uses the snapshot it was opened with so a later
/// permission change shows as closed, not as a different request.
private struct InboxNoticeDestination: View {
    @EnvironmentObject private var hosts: HostsModel
    let item: InboxItem

    var body: some View {
        if let host = hosts.host(item.host) {
            if let live = host.notices.first(where: { $0.id == item.notice.id }) {
                if host.canAnswer(item.notice) {
                    PermissionView(notice: item.notice)
                        .environmentObject(host)
                } else {
                    PeekView(notice: live)
                        .environmentObject(host)
                }
            } else {
                EmptyStateView(
                    icon: "bell.slash",
                    title: "Notice is gone",
                    message: "The computer no longer lists this notice."
                )
            }
        } else {
            EmptyStateView(
                icon: "desktopcomputer",
                title: "Computer not found",
                message: "This computer is no longer paired on this iPhone."
            )
        }
    }
}

/// A notification tap destination: resolved by host and notice id only.
private struct NotificationNoticeDestination: View {
    @EnvironmentObject private var hosts: HostsModel
    let route: NoticeRoute
    @State private var snapshot: Notice?
    @State private var resolved = false

    var body: some View {
        Group {
            if let snapshot, let host = hosts.host(route.hostId) {
                if host.canAnswer(snapshot) {
                    PermissionView(notice: snapshot)
                        .environmentObject(host)
                } else {
                    PeekView(notice: snapshot)
                        .environmentObject(host)
                }
            } else if resolved {
                EmptyStateView(
                    icon: "bell.slash",
                    title: "Notice is gone",
                    message: "The computer no longer lists this notice."
                )
            } else {
                LoadingStateView(title: "Opening notice…")
            }
        }
        .task(id: route) {
            guard let host = hosts.host(route.hostId) else {
                resolved = true
                return
            }
            snapshot = host.notices.first { $0.id == route.noticeId }
            resolved = true
        }
    }
}

struct NoticeRow: View {
    let notice: Notice
    var answerable = false
    /// The computer, when more than one is paired.
    var computer: String? = nil
    var room: String? = nil
    @EnvironmentObject private var links: LinkCoordinator

    private var stateText: String {
        NoticeStateText.text(notice.state)
    }

    private var stateTone: Tone {
        switch notice.state {
        case "waiting_permission", "waiting_input": return .warning
        case "failed": return .danger
        case "completed", "done": return .success
        case "running": return .info
        default: return .neutral
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            ViewThatFits(in: .horizontal) {
                HStack(alignment: .firstTextBaseline, spacing: 8) {
                    agentTitle
                    Spacer(minLength: 4)
                    createdText
                }
                VStack(alignment: .leading, spacing: 2) {
                    agentTitle
                    createdText
                }
            }
            HStack(spacing: 6) {
                StatusBadge(
                    text: stateText,
                    icon: answerable ? "hand.raised.fill" : NoticeStateText.icon(notice.state),
                    tone: answerable ? .warning : stateTone
                )
                if let computer {
                    Text(computer)
                        .font(.caption)
                        .foregroundStyle(Theme.textSecondary)
                        .lineLimit(1)
                }
                Spacer(minLength: 0)
            }
            if !notice.project.isEmpty {
                Text(notice.project)
                    .font(.subheadline)
                    .foregroundStyle(Theme.textSecondary)
                    .lineLimit(1)
            }
            if answerable, let prompt = notice.permission {
                Text(prompt.summary.isEmpty ? AgentName.title(notice) : prompt.summary)
                    .font(.themeMono(.footnote))
                    .foregroundStyle(Theme.textPrimary)
                    .lineLimit(2)
                    .padding(8)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(Theme.codeBackground, in: RoundedRectangle(cornerRadius: Theme.Radius.small))
            } else if let text = notice.text {
                Text(LinkText.attributed(text, project: notice.projectId, room: room))
                    .font(.subheadline)
                    .foregroundStyle(Theme.textPrimary)
                    .lineLimit(3)
                    .environment(\.openURL, links.openURLAction(project: notice.projectId, room: room))
            }
        }
        .padding(.vertical, 4)
        .frame(minHeight: Theme.tapTarget, alignment: .leading)
        .accessibilityElement(children: .combine)
        .accessibilityLabel(accessibilityText)
        .accessibilityValue(answerable ? "Can answer on this iPhone" : "")
        .accessibilityHint(answerable ? "Opens the permission review." : "Opens the screen snapshot.")
    }

    private var agentTitle: some View {
        Text(AgentName.display(notice.agent))
            .font(.headline)
            .foregroundStyle(Theme.textPrimary)
            .fixedSize(horizontal: false, vertical: true)
    }

    @ViewBuilder private var createdText: some View {
        if let created = notice.created {
            Text(created, style: .relative)
                .font(.caption)
                .foregroundStyle(Theme.textSecondary)
        }
    }

    private var accessibilityText: String {
        var parts = [AgentName.display(notice.agent), stateText]
        if let computer { parts.append(computer) }
        if !notice.project.isEmpty { parts.append(notice.project) }
        if answerable {
            parts.append("Needs your answer")
        } else if let text = notice.text {
            parts.append(text)
        }
        return parts.joined(separator: ", ")
    }
}
