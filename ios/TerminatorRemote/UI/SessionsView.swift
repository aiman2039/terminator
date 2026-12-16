import SwiftUI

/// The Terminals tab: a computer switcher, then that computer's sessions.
struct TerminalsView: View {
    @EnvironmentObject private var hosts: HostsModel

    var body: some View {
        NavigationStack {
            Group {
                if let host = hosts.host(hosts.selected) ?? hosts.hosts.first {
                    if let block = host.pairing.blocked {
                        BlockedView(host: host, block: block)
                    } else {
                        SessionsView(host: host).id(host.id)
                    }
                }
            }
            .toolbar {
                if hosts.hosts.count > 1 {
                    ToolbarItem(placement: .principal) {
                        Picker("Computer", selection: $hosts.selected) {
                            ForEach(hosts.hosts) { host in
                                Text(host.name).tag(Optional(host.id))
                            }
                        }
                        .pickerStyle(.menu)
                    }
                }
            }
        }
    }
}

/// Projects and sessions of one computer (`hosts_info`).
struct SessionsView: View {
    @ObservedObject var host: HostClient
    @State private var error: String?
    @State private var creating = false
    @State private var opened: OpenedScreen?

    var body: some View {
        List {
            StatusRow(status: host.status, name: host.name, reconnect: { host.connect() })
            if host.relayOutdated {
                Label(RemoteError.updateRelayText, systemImage: "arrow.up.circle")
                    .foregroundStyle(.orange)
            }
            if !host.terminalAccess {
                Text("Terminal access is off. Turn on Settings → iPhone → Allow terminal access on the computer, and give this iPhone View or Full control.")
                    .foregroundStyle(.secondary)
            } else if let info = host.hostsInfo {
                ForEach(info.projects) { project in
                    Section(project.name) {
                        ForEach(info.sessions.filter { $0.project == project.id && $0.live }) { session in
                            Button { open(session, control: info.canControl) } label: { SessionRow(session: session) }
                        }
                    }
                }
            }
            if let error {
                Text(error).foregroundStyle(.red)
            }
        }
        .navigationTitle(host.name)
        .refreshable { await load() }
        .task(id: host.status) { if host.status == .online { await load() } }
        .toolbar {
            if host.hostsInfo?.canControl == true {
                ToolbarItem(placement: .topBarTrailing) {
                    Button { creating = true } label: { Image(systemName: "plus") }
                        .accessibilityLabel("New terminal")
                }
            }
        }
        .sheet(isPresented: $creating) {
            NewTerminalSheet(host: host)
        }
        .fullScreenCover(item: $opened) { screen in
            SessionScreen(host: host, opened: screen)
        }
        .onChange(of: host.createdSession) { _, created in openCreated(created) }
    }

    private func load() async {
        guard host.terminalAccess else { return }
        do {
            try await host.loadHosts()
            error = nil
        } catch {
            self.error = RemoteError.describe(error)
        }
    }

    private func open(_ session: SessionInfo, control: Bool) {
        opened = OpenedScreen(session: session, control: control)
    }

    private func openCreated(_ id: String?) {
        guard let id, let session = host.hostsInfo?.sessions.first(where: { $0.id == id }) else { return }
        host.createdSession = nil
        open(session, control: true)
    }
}

/// What the full-screen session view opens.
struct OpenedScreen: Identifiable {
    let session: SessionInfo
    let control: Bool

    var id: String { session.id }
}

private struct SessionRow: View {
    let session: SessionInfo

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            HStack {
                Image(systemName: session.kind == "agent" ? "sparkles" : session.kind == "editor" ? "doc.text" : "terminal")
                Text(session.label).lineLimit(1)
                Spacer()
                if let controller = session.controller {
                    Label(controller, systemImage: "iphone").font(.caption).labelStyle(.titleAndIcon)
                }
            }
            HStack(spacing: 6) {
                if let agent = session.agent { Text(AgentName.display(agent)) }
                if let state = session.agentState { Text(state.replacingOccurrences(of: "_", with: " ")) }
                Text("\(session.cols)×\(session.rows)")
                if session.desktopAttached { Image(systemName: "desktopcomputer") }
            }
            .font(.caption)
            .foregroundStyle(.secondary)
        }
    }
}

/// New terminal in a project (Full control). A local shell only.
private struct NewTerminalSheet: View {
    @ObservedObject var host: HostClient
    @Environment(\.dismiss) private var dismiss
    @State private var error: String?

    var body: some View {
        NavigationStack {
            List {
                ForEach(host.hostsInfo?.projects.filter { !$0.remote } ?? []) { project in
                    Button(project.name) { create(project) }
                }
                if let error { Text(error).foregroundStyle(.red) }
            }
            .navigationTitle("New terminal")
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
            }
        }
    }

    private func create(_ project: ProjectInfo) {
        Task {
            do {
                try await host.createTerminal(project: project.id)
                dismiss()
            } catch {
                self.error = RemoteError.describe(error)
            }
        }
    }
}
