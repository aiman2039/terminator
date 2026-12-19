import SwiftUI

/// The Agents inbox of every paired computer, tagged by computer.
struct NoticesView: View {
    @EnvironmentObject private var hosts: HostsModel
    @EnvironmentObject private var links: LinkCoordinator
    @State private var replying: InboxItem?
    @State private var showSettings = false
    @State private var actionError: String?
    @State private var path: [InboxItem] = []

    var body: some View {
        NavigationStack(path: $path) {
            List {
                ForEach(hosts.hosts) { host in
                    HostStatusRow(host: host)
                }
                ForEach(hosts.inbox) { item in
                    if let host = hosts.host(item.host) {
                        NavigationLink(value: item) {
                            NoticeRow(
                                notice: item.notice,
                                answerable: host.canAnswer(item.notice),
                                computer: computerTag(host),
                                room: host.id
                            )
                        }
                        .swipeActions(edge: .trailing) {
                            Button("Dismiss", role: .destructive) { act { try await host.dismiss(item.notice) } }
                            Button("Snooze 15 min") { act { try await host.snooze(item.notice) } }
                                .tint(.orange)
                        }
                        .swipeActions(edge: .leading) {
                            Button("Reply") { replying = item }
                                .tint(.blue)
                        }
                    }
                }
                if hosts.inbox.isEmpty, hosts.hosts.contains(where: { $0.status == .online }) {
                    Text("No notices.").foregroundStyle(.secondary)
                }
            }
            .refreshable { await hosts.refreshAll() }
            .navigationTitle("Inbox")
            .navigationDestination(for: InboxItem.self) { item in
                if let host = hosts.host(item.host) {
                    // Rows with an open permission prompt open the permission screen.
                    Group {
                        if host.canAnswer(item.notice) {
                            PermissionView(notice: item.notice)
                        } else {
                            PeekView(notice: item.notice)
                        }
                    }
                    .environmentObject(host)
                }
            }
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    Button { showSettings = true } label: { Image(systemName: "gearshape") }
                        .accessibilityLabel("Settings")
                }
            }
            .sheet(item: $replying) { item in
                if let host = hosts.host(item.host) {
                    ReplySheet(notice: item.notice).environmentObject(host)
                }
            }
            .sheet(isPresented: $showSettings) {
                SettingsView().environmentObject(links)
            }
            .alert("Not done", isPresented: Binding(get: { actionError != nil }, set: { if !$0 { actionError = nil } })) {
                Button("OK", role: .cancel) {}
            } message: {
                Text(actionError ?? "")
            }
            .task { await takePendingNotice() }
            .onChange(of: hosts.pendingRoute) { _, _ in
                Task { await takePendingNotice() }
            }
        }
    }

    /// A `terminator://notice` link or notification tap switches the inbox
    /// and pushes the matching notice; a missing notice shows an error screen.
    private func takePendingNotice() async {
        guard let route = hosts.pendingRoute, case let .notice(id) = route.destination else { return }
        func match() -> InboxItem? {
            hosts.inbox.first { item in
                item.notice.id == id && (route.room == nil || item.host == route.room)
            }
        }
        if let item = match() {
            path = [item]
            hosts.pendingRoute = nil
            return
        }
        let host = hosts.host(route.room) ?? hosts.host(hosts.selected) ?? hosts.hosts.first
        if let host {
            await host.refresh()
            if let item = match() {
                path = [item]
                hosts.pendingRoute = nil
                return
            }
        }
        hosts.pendingRoute = nil
        hosts.routeError = "This notice is gone or it is on another computer."
    }

    /// The computer name, only when more than one is paired.
    private func computerTag(_ host: HostClient) -> String? {
        hosts.hosts.count > 1 ? host.name : nil
    }

    private func act(_ work: @escaping () async throws -> Void) {
        Task {
            do { try await work() } catch { actionError = RemoteError.describe(error) }
        }
    }
}

/// Status of one computer; a blocked computer opens its explanation.
private struct HostStatusRow: View {
    @ObservedObject var host: HostClient

    var body: some View {
        if let block = host.pairing.blocked {
            NavigationLink {
                BlockedView(host: host, block: block)
            } label: {
                Label("\(host.name): \(block.title)", systemImage: "exclamationmark.octagon")
                    .foregroundStyle(.red)
            }
        } else {
            StatusRow(status: host.status, name: host.name, reconnect: { host.connect() })
        }
    }
}

struct StatusRow: View {
    let status: LinkStatus
    var name: String = ""
    let reconnect: () -> Void

    var body: some View {
        switch status {
        case .online:
            EmptyView()
        case .idle, .connecting:
            Label("\(name) Connecting…", systemImage: "antenna.radiowaves.left.and.right")
                .foregroundStyle(.secondary)
        case .waitingForComputer:
            Label("Waiting for \(name.isEmpty ? "the computer" : name) to come online", systemImage: "desktopcomputer")
                .foregroundStyle(.secondary)
        case let .offline(message):
            Label(name.isEmpty ? message : "\(name): \(message)", systemImage: "exclamationmark.triangle")
                .foregroundStyle(.orange)
        case .locked:
            Button {
                reconnect()
            } label: {
                Label("Connect with Face ID", systemImage: "faceid")
            }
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

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack {
                Text(notice.agent).font(.headline)
                if answerable {
                    Label("Answer", systemImage: "hand.raised.fill")
                        .labelStyle(.iconOnly)
                        .foregroundStyle(.orange)
                        .accessibilityLabel("Waiting for your answer")
                }
                Spacer()
                if let created = notice.created {
                    Text(created, style: .relative)
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
            }
            HStack {
                if let computer {
                    Text(computer).lineLimit(1)
                    Text("·")
                }
                Text(notice.project).lineLimit(1)
                Text("·")
                Text(notice.state)
            }
            .font(.subheadline)
            .foregroundStyle(.secondary)
            if answerable, let prompt = notice.permission {
                Text(prompt.summary.isEmpty ? AgentName.title(notice) : prompt.summary)
                    .font(.system(.callout, design: .monospaced))
                    .lineLimit(2)
            } else if let text = notice.text {
                Text(LinkText.attributed(text, project: notice.projectId, room: room))
                    .font(.body)
                    .lineLimit(4)
                    .environment(\.openURL, links.openURLAction(project: notice.projectId, room: room))
            }
        }
    }
}
