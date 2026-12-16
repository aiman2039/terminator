import SwiftUI

/// The Agents inbox of the paired computer.
struct NoticesView: View {
    @EnvironmentObject private var client: RemoteClient
    @State private var replying: Notice?
    @State private var showSettings = false
    @State private var actionError: String?

    var body: some View {
        NavigationStack {
            List {
                StatusRow(status: client.status, reconnect: { client.connect() })
                ForEach(client.notices) { notice in
                    NavigationLink(value: notice) {
                        NoticeRow(notice: notice, answerable: client.canAnswer(notice))
                    }
                    .swipeActions(edge: .trailing) {
                        Button("Dismiss", role: .destructive) { act { try await client.dismiss(notice) } }
                        Button("Snooze 15 min") { act { try await client.snooze(notice) } }
                            .tint(.orange)
                    }
                    .swipeActions(edge: .leading) {
                        Button("Reply") { replying = notice }
                            .tint(.blue)
                    }
                }
                if client.notices.isEmpty, client.status == .online {
                    Text("No notices.").foregroundStyle(.secondary)
                }
            }
            .refreshable { await client.refresh() }
            .navigationTitle("Notices")
            .navigationDestination(for: Notice.self) { notice in
                // Rows with an open permission prompt open the permission screen.
                if client.canAnswer(notice) {
                    PermissionView(notice: notice)
                } else {
                    PeekView(notice: notice)
                }
            }
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    Button { showSettings = true } label: { Image(systemName: "gearshape") }
                        .accessibilityLabel("Settings")
                }
            }
            .sheet(item: $replying) { notice in
                ReplySheet(notice: notice)
            }
            .sheet(isPresented: $showSettings) {
                SettingsView()
            }
            .alert("Not done", isPresented: Binding(get: { actionError != nil }, set: { if !$0 { actionError = nil } })) {
                Button("OK", role: .cancel) {}
            } message: {
                Text(actionError ?? "")
            }
        }
    }

    private func act(_ work: @escaping () async throws -> Void) {
        Task {
            do { try await work() } catch { actionError = RemoteClient.describe(error) }
        }
    }
}

private struct StatusRow: View {
    let status: LinkStatus
    let reconnect: () -> Void

    var body: some View {
        switch status {
        case .online:
            EmptyView()
        case .idle, .connecting:
            Label("Connecting…", systemImage: "antenna.radiowaves.left.and.right")
                .foregroundStyle(.secondary)
        case .waitingForComputer:
            Label("Waiting for the computer to come online", systemImage: "desktopcomputer")
                .foregroundStyle(.secondary)
        case let .offline(message):
            Label(message, systemImage: "exclamationmark.triangle")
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
                Text(text).font(.body).lineLimit(3)
            }
        }
    }
}
