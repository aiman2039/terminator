import SwiftUI
import UIKit
import UserNotifications

/// Whether notifications are on, for the push banner on Now.
@MainActor
final class PushStatusModel: ObservableObject {
    @Published private(set) var enabled = PushRegistration.enabled
    @Published private(set) var status: UNAuthorizationStatus = .notDetermined
    @Published private(set) var error: String?

    struct Banner {
        let text: String
        let icon: String
        let tone: Tone
        let actionTitle: String?
        let action: (() -> Void)?
    }

    func refresh() async {
        enabled = PushRegistration.enabled
        status = await PushRegistration.authorizationStatus()
        error = PushRegistration.registrationError
    }

    var banner: Banner? {
        if status == .denied {
            return Banner(
                text: "Notifications are off in iPhone Settings. Turn them on to get alerts when an agent is done or waits for permission.",
                icon: "bell.slash.fill",
                tone: .warning,
                actionTitle: "Open Settings",
                action: { PushRegistration.openSystemSettings() }
            )
        }
        if !enabled {
            return Banner(
                text: "Notifications are off. Turn them on to get alerts when an agent is done or waits for permission.",
                icon: "bell.slash.fill",
                tone: .neutral,
                actionTitle: "Turn on",
                action: { [weak self] in Task { await self?.enable() } }
            )
        }
        if let error {
            return Banner(
                text: "Push registration failed: \(error)",
                icon: "exclamationmark.triangle.fill",
                tone: .warning,
                actionTitle: "Retry",
                action: { [weak self] in
                    PushRegistration.recordRegistrationSuccess()
                    UIApplication.shared.registerForRemoteNotifications()
                    Task { await self?.refresh() }
                }
            )
        }
        return nil
    }

    private func enable() async {
        let granted = await PushRegistration.enable()
        await refresh()
        if !granted {
            error = "Notifications were not allowed. Open Settings and turn on Notifications for Terminator Remote."
        }
    }
}

/// One notice in a list: opens the review or snapshot, with Open chat, Reply
/// (only while the agent waits for input), Snooze and Dismiss as swipe actions
/// and in the context menu.
struct NoticeListRow: View {
    let item: InboxItem
    @ObservedObject var host: HostClient
    /// The computer name, only when more than one is paired.
    let computer: String?
    let reply: () -> Void
    let act: (@escaping () async throws -> Void) -> Void
    @EnvironmentObject private var hosts: HostsModel

    var body: some View {
        let answerable = host.canAnswer(item.notice)
        let session = host.openableSession(item.notice)
        NavigationLink(value: item) {
            VStack(alignment: .leading, spacing: 4) {
                NoticeRow(
                    notice: item.notice,
                    answerable: answerable,
                    computer: computer,
                    room: host.id
                )
                // A permission row leads to its review first.
                if let session, NoticeRules.isWaiting(item.notice), !answerable {
                    OpenChatButton(host: host, session: session)
                        .font(.subheadline.weight(.semibold))
                        .frame(minHeight: Theme.tapTarget)
                        .buttonStyle(.borderless)
                }
            }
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
            if NoticeRules.canReply(item.notice) {
                Button(action: reply) {
                    Label("Reply", systemImage: "arrowshape.turn.up.left")
                }
                .tint(Theme.accent)
            }
            if let session {
                OpenChatButton(host: host, session: session)
                    .tint(Theme.info)
            }
        }
        .contextMenu {
            Button {
                hosts.pendingTap = TapTarget(hostId: item.host, kind: .notice(item.notice.id))
            } label: {
                Label(
                    answerable ? "Review permission" : "Review screen",
                    systemImage: answerable ? "hand.raised" : "rectangle.dashed"
                )
            }
            if let session {
                OpenChatButton(host: host, session: session)
            }
            if NoticeRules.canReply(item.notice) {
                Button(action: reply) {
                    Label("Reply", systemImage: "arrowshape.turn.up.left")
                }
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
                LocalPasteboard.string = summary
                Announce.say("Notice summary copied.")
            } label: {
                Label("Copy summary", systemImage: "doc.on.doc")
            }
        }
    }
}

/// Status of one computer on Now: a blocked row or a compact offline banner.
struct HostStatusRow: View {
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
struct InboxNoticeDestination: View {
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
struct NotificationNoticeDestination: View {
    @EnvironmentObject private var hosts: HostsModel
    let hostId: String
    let noticeId: String
    @State private var snapshot: Notice?
    @State private var resolved = false

    var body: some View {
        Group {
            if let snapshot, let host = hosts.host(hostId) {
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
        .task {
            guard let host = hosts.host(hostId) else {
                resolved = true
                return
            }
            snapshot = host.notices.first { $0.id == noticeId }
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
