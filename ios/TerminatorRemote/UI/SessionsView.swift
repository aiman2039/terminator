import SwiftUI
import UIKit

/// The Projects tab: a computer switcher, then that computer's projects.
struct ProjectsView: View {
    @EnvironmentObject private var hosts: HostsModel

    var body: some View {
        Group {
            if let host = hosts.host(hosts.selected) ?? hosts.hosts.first {
                if let block = host.pairing.blocked {
                    BlockedView(host: host, block: block)
                } else {
                    ProjectListView(host: host).id(host.id)
                }
            }
        }
    }
}

/// A pushed project screen, optionally with a tab, file and line.
struct ProjectRoute: Hashable {
    let projectId: String
    let tab: AppTab?
    let path: String?
    let line: Int?
}

/// Projects of one computer, from `hosts_info`.
private struct ProjectListView: View {
    @ObservedObject var host: HostClient
    @EnvironmentObject private var hosts: HostsModel
    @EnvironmentObject private var links: LinkCoordinator
    @State private var query = ""
    @State private var pinned: Set<String> = []
    @State private var error: String?
    @State private var showSettings = false
    @State private var path: [ProjectRoute] = []

    private var pins: ProjectPins { ProjectPins(host: host.id) }
    private var trimmedQuery: String { query.trimmingCharacters(in: .whitespacesAndNewlines) }

    var body: some View {
        NavigationStack(path: $path) {
            projectList
                .navigationDestination(for: ProjectRoute.self) { route in
                    if let info = host.hostsInfo,
                       let project = info.projects.first(where: { $0.id == route.projectId }) {
                        ProjectScreen(
                            host: host,
                            project: project,
                            initialTab: route.tab ?? .sessions,
                            initialPath: route.path,
                            initialLine: route.line
                        )
                    } else {
                        Text("This project is not on the computer.")
                            .foregroundStyle(.secondary)
                            .padding()
                    }
                }
        }
        .task(id: hosts.pendingRoute) { await handlePendingRoute() }
        .onChange(of: host.hostsInfo) { _, _ in takePendingRoute() }
    }

    private var projectList: some View {
        VStack(spacing: 0) {
            if host.terminalAccess && host.hostsInfo != nil {
                filterBar
            }
            ScrollView {
                VStack(alignment: .leading, spacing: 10) {
                    StatusRow(status: host.status, name: host.name, reconnect: { host.connect() })
                    if host.relayOutdated {
                        Label(RemoteError.updateRelayText, systemImage: "arrow.up.circle")
                            .foregroundStyle(.orange)
                            .font(.footnote)
                    }
                    if !host.terminalAccess {
                        accessOffCard
                    } else if let info = host.hostsInfo {
                        if host.status == .online {
                            HStack(spacing: 6) {
                                Circle()
                                    .fill(host.status == .online ? Color.green : Color.orange)
                                    .frame(width: 8, height: 8)
                                Text(host.name)
                                Text("·")
                                Text(host.status == .online ? "Online" : "Connecting")
                                Spacer()
                                Text(projectCount(info))
                            }
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .padding(.horizontal, 4)
                        }
                        ForEach(visibleProjects(info)) { project in
                            HStack(spacing: 6) {
                                NavigationLink(value: ProjectRoute(projectId: project.id, tab: nil, path: nil, line: nil)) {
                                    ProjectCard(project: project, sessions: info.sessions.filter { $0.project == project.id && $0.live })
                                }
                                .buttonStyle(.plain)
                                .frame(maxWidth: .infinity)
                                Button { togglePin(project) } label: {
                                    Image(systemName: pinned.contains(project.id) ? "pin.fill" : "pin")
                                        .font(.subheadline)
                                        .foregroundStyle(pinned.contains(project.id) ? Color.accentColor : Color.secondary)
                                        .frame(width: 32, height: 44)
                                }
                                .buttonStyle(.plain)
                                .accessibilityLabel(pinned.contains(project.id) ? "Unpin \(project.name)" : "Pin \(project.name)")
                            }
                        }
                        if info.projects.isEmpty {
                            emptyCard("No projects on this computer.")
                        } else if visibleProjects(info).isEmpty {
                            emptyCard(trimmedQuery.isEmpty ? "No projects with an available folder." : "No projects match “\(trimmedQuery)”.")
                        }
                        let missing = info.projects.filter(\.missing).count
                        if missing > 0 {
                            Text("\(missing) project folder\(missing == 1 ? "" : "s") not found on the computer. Use Locate Folder or Remove Project in Terminator on the computer.")
                                .font(.footnote)
                                .foregroundStyle(.secondary)
                                .padding(.horizontal, 4)
                        }
                    } else if error == nil {
                        HStack(spacing: 8) {
                            ProgressView()
                            Text("Loading projects…").foregroundStyle(.secondary)
                        }
                        .font(.footnote)
                        .padding(.horizontal, 4)
                    }
                    if let error {
                        Text(error).font(.footnote).foregroundStyle(.red).padding(.horizontal, 4)
                    }
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 8)
            }
            .refreshable { await load() }
        }
        .background(Color(uiColor: .systemGroupedBackground))
        .navigationTitle("Projects")
        .task { pinned = pins.all() }
        .task(id: host.status) { if host.status == .online { await load() } }
        .task(id: host.terminalAccess) { if host.status == .online { await load() } }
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
            ToolbarItem(placement: .topBarTrailing) {
                Button { showSettings = true } label: { Image(systemName: "gearshape") }
                    .accessibilityLabel("Settings")
            }
        }
        .sheet(isPresented: $showSettings) {
            SettingsView().environmentObject(links)
        }
    }

    private var filterBar: some View {
        HStack(spacing: 6) {
            Image(systemName: "magnifyingglass")
                .foregroundStyle(.secondary)
            TextField("Filter projects", text: $query)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
            if !query.isEmpty {
                Button { query = "" } label: {
                    Image(systemName: "xmark.circle.fill")
                        .foregroundStyle(.secondary)
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Clear filter")
            }
        }
        .font(.subheadline)
        .padding(.horizontal, 10)
        .padding(.vertical, 8)
        .background(Color(uiColor: .secondarySystemGroupedBackground), in: RoundedRectangle(cornerRadius: 10))
        .padding(.horizontal, 16)
        .padding(.top, 8)
        .padding(.bottom, 2)
    }

    private func projectCount(_ info: HostsInfo) -> String {
        let usable = info.projects.filter { !$0.missing }
        let total = usable.count
        let shown = visibleProjects(info).count
        if trimmedQuery.isEmpty {
            return "\(total) project\(total == 1 ? "" : "s")"
        }
        return "\(shown) of \(total) project\(total == 1 ? "" : "s")"
    }

    private func visibleProjects(_ info: HostsInfo) -> [ProjectInfo] {
        let usable = info.projects.filter { !$0.missing }
        let filtered = trimmedQuery.isEmpty
            ? usable
            : usable.filter { $0.name.localizedCaseInsensitiveContains(trimmedQuery) }
        return filtered.enumerated()
            .sorted { left, right in
                let leftPinned = pinned.contains(left.element.id)
                let rightPinned = pinned.contains(right.element.id)
                if leftPinned != rightPinned { return leftPinned }
                return left.offset < right.offset
            }
            .map(\.element)
    }

    private func togglePin(_ project: ProjectInfo) {
        withAnimation {
            pinned = pins.toggle(project.id)
        }
    }

    private var accessOffCard: some View {
        VStack(alignment: .leading, spacing: 4) {
            Label("Terminal access is off", systemImage: "lock")
                .font(.subheadline.weight(.semibold))
            Text("Turn on Settings → Notifications → iPhone app → Allow terminal access on the computer, and give this iPhone View or Full control.")
                .font(.footnote)
                .foregroundStyle(.secondary)
        }
        .padding(12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Color(uiColor: .secondarySystemGroupedBackground), in: RoundedRectangle(cornerRadius: 12))
    }

    private func emptyCard(_ text: String) -> some View {
        Text(text)
            .font(.footnote)
            .foregroundStyle(.secondary)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(14)
            .background(Color(uiColor: .secondarySystemGroupedBackground), in: RoundedRectangle(cornerRadius: 12))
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

    /// A `terminator://project` or `file` link switches host, then pushes.
    private func handlePendingRoute() async {
        guard let route = hosts.pendingRoute,
              case .project = route.destination
        else { return }
        if host.terminalAccess && host.hostsInfo == nil {
            do {
                try await host.loadHosts()
            } catch {
                hosts.pendingRoute = nil
                hosts.routeError = RemoteError.describe(error)
                return
            }
        }
        takePendingRoute()
    }

    private func takePendingRoute() {
        guard let route = hosts.pendingRoute,
              case let .project(id, tab, filePath, line) = route.destination
        else { return }
        guard route.room == nil || route.room == host.id else { return }
        guard let info = host.hostsInfo else { return }
        guard info.projects.contains(where: { $0.id == id }) else {
            hosts.pendingRoute = nil
            hosts.routeError = "This project is not on the computer."
            return
        }
        hosts.pendingRoute = nil
        path = [ProjectRoute(projectId: id, tab: tab, path: filePath, line: line)]
    }
}

/// One project card on the Projects tab.
private struct ProjectCard: View {
    let project: ProjectInfo
    let sessions: [SessionInfo]

    private var waiting: Int {
        sessions.filter { session in
            guard let state = session.agentState else { return false }
            return state.contains("waiting")
        }.count
    }

    private var active: Int { max(0, sessions.count - waiting) }

    var body: some View {
        HStack(spacing: 11) {
            ProjectIcon(name: project.name)
            VStack(alignment: .leading, spacing: 4) {
                Text(project.name)
                    .font(.headline)
                    .foregroundStyle(.primary)
                    .lineLimit(1)
                Text(sessions.isEmpty ? "No open terminals" : "\(sessions.count) open terminal\(sessions.count == 1 ? "" : "s")")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                if !sessions.isEmpty {
                    HStack(spacing: 6) {
                        if waiting > 0 {
                            StatusPill(text: "\(waiting) waiting", color: .orange)
                        }
                        if active > 0 {
                            StatusPill(text: "\(active) running", color: .green)
                        }
                    }
                }
            }
            Spacer(minLength: 4)
            Image(systemName: "chevron.right")
                .font(.caption.weight(.semibold))
                .foregroundStyle(.tertiary)
        }
        .padding(12)
        .background(Color(uiColor: .secondarySystemGroupedBackground), in: RoundedRectangle(cornerRadius: 15))
        .overlay(
            RoundedRectangle(cornerRadius: 15)
                .strokeBorder(Color.primary.opacity(0.06))
        )
    }
}

/// A stable colored square with the project's first letter.
private struct ProjectIcon: View {
    let name: String

    private static let colors: [Color] = [
        Color(red: 0.06, green: 0.09, blue: 0.16),
        Color(red: 0.15, green: 0.39, blue: 0.92),
        Color(red: 0.49, green: 0.23, blue: 0.93),
        Color(red: 0.05, green: 0.46, blue: 0.43),
        Color(red: 0.86, green: 0.30, blue: 0.30),
        Color(red: 0.75, green: 0.45, blue: 0.08),
    ]

    private var color: Color {
        let sum = name.unicodeScalars.reduce(0) { $0 + Int($1.value) }
        return Self.colors[abs(sum) % Self.colors.count]
    }

    var body: some View {
        RoundedRectangle(cornerRadius: 10)
            .fill(color)
            .frame(width: 36, height: 36)
            .overlay(
                Text(String(name.first ?? "?").uppercased())
                    .font(.system(size: 15, weight: .heavy))
                    .foregroundStyle(.white)
            )
    }
}

private struct InitialFileTarget: Identifiable, Hashable {
    let id = UUID()
    let path: String
    let line: Int?
}

/// All open terminals of one project, plus the New Terminal action, and the
/// review Changes and Files tabs when the computer supports `remote-review-v1`.
private struct ProjectScreen: View {
    @ObservedObject var host: HostClient
    let project: ProjectInfo
    @EnvironmentObject private var links: LinkCoordinator
    @State private var tab: AppTab
    @State private var initialFile: InitialFileTarget?
    @State private var opened: OpenedScreen?
    @State private var createError: String?
    @State private var loadError: String?

    init(
        host: HostClient,
        project: ProjectInfo,
        initialTab: AppTab = .sessions,
        initialPath: String? = nil,
        initialLine: Int? = nil
    ) {
        self.host = host
        self.project = project
        _tab = State(initialValue: initialTab)
        _initialFile = State(initialValue: initialPath.map { InitialFileTarget(path: $0, line: initialLine) })
    }

    /// The button stays busy until `term_created` arrives or the request fails.
    private var creating: Bool { host.createPending }

    private var info: HostsInfo? { host.hostsInfo }
    private var canControl: Bool { info?.canControl == true }
    private var sessions: [SessionInfo] {
        info?.sessions.filter { $0.project == project.id && $0.live } ?? []
    }

    var body: some View {
        VStack(spacing: 0) {
            if host.reviewCapability {
                Picker("Project view", selection: $tab) {
                    Text("Sessions").tag(AppTab.sessions)
                    Text("Changes").tag(AppTab.changes)
                    Text("Files").tag(AppTab.files)
                }
                .pickerStyle(.segmented)
                .padding(.horizontal, 16)
                .padding(.vertical, 8)
                .background(Color(uiColor: .systemGroupedBackground))
            }
            switch tab {
            case .sessions:
                sessionsContent
            case .changes:
                ScrollView {
                    ReviewChangesView(host: host, project: project)
                        .padding(.horizontal, 16)
                        .padding(.vertical, 8)
                }
                .background(Color(uiColor: .systemGroupedBackground))
            case .files:
                ScrollView {
                    ReviewFilesView(host: host, project: project)
                        .padding(.horizontal, 16)
                        .padding(.vertical, 8)
                }
                .background(Color(uiColor: .systemGroupedBackground))
            }
        }
        .background(Color(uiColor: .systemGroupedBackground))
        .navigationTitle(project.name)
        .navigationBarTitleDisplayMode(.inline)
        .task {
            openCreated()
            await load()
            openCreated()
        }
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                StatusPill(text: canControl ? "Full control" : "View only", color: canControl ? .green : .gray)
            }
        }
        .fullScreenCover(item: $opened) { screen in
            SessionScreen(host: host, opened: screen)
                .environmentObject(links)
        }
        .navigationDestination(item: $initialFile) { target in
            ReviewFileScreen(
                host: host,
                project: project,
                path: target.path,
                line: target.line,
                initialMode: .file
            )
        }
        .onChange(of: host.createdSession) { _, _ in openCreated() }
        .onChange(of: host.hostsInfo) { _, _ in openCreated() }
    }

    private var sessionsContent: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 10) {
                if !host.terminalAccess {
                    infoCard("Terminal access is off. Turn it on in Terminator on the computer.", icon: "lock")
                } else {
                    if canControl {
                        Button { create() } label: {
                            HStack(spacing: 7) {
                                if creating {
                                    ProgressView().tint(.white)
                                } else {
                                    Image(systemName: "plus.circle.fill")
                                }
                                Text(creating ? "Creating…" : "New Terminal")
                                    .font(.subheadline.weight(.semibold))
                            }
                            .frame(maxWidth: .infinity)
                            .padding(.vertical, 12)
                            .background(Color.accentColor, in: RoundedRectangle(cornerRadius: 13))
                            .foregroundStyle(.white)
                        }
                        .buttonStyle(.plain)
                        .disabled(creating)
                        Text("Creates a new shell in \(project.name) and opens it")
                            .font(.caption2)
                            .foregroundStyle(.secondary)
                            .frame(maxWidth: .infinity, alignment: .center)
                    } else {
                        infoCard("View only. Turn on Full control for this iPhone on the computer to create terminals.", icon: "eye")
                    }
                    if let message = createError ?? host.createdError {
                        Text(message).font(.footnote).foregroundStyle(.red)
                    }
                    HStack {
                        Text("OPEN TERMINALS")
                            .font(.caption2.weight(.bold))
                            .foregroundStyle(.secondary)
                            .tracking(0.7)
                        Spacer()
                        if !sessions.isEmpty {
                            Text("\(sessions.count)").font(.caption.weight(.medium)).foregroundStyle(.secondary)
                        }
                    }
                    .padding(.horizontal, 4)
                    .padding(.top, 8)

                    if sessions.isEmpty {
                        if let loadError {
                            infoCard(loadError, icon: "exclamationmark.triangle")
                        } else {
                            infoCard("No open terminals in this project.", icon: "terminal")
                        }
                    } else {
                        ForEach(sessions) { session in
                            Button { open(session) } label: {
                                SessionCard(session: session)
                            }
                            .buttonStyle(.plain)
                        }
                    }
                }
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 10)
        }
        .refreshable { await load() }
    }

    private func infoCard(_ text: String, icon: String) -> some View {
        Label(text, systemImage: icon)
            .font(.footnote)
            .foregroundStyle(.secondary)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(14)
            .background(Color(uiColor: .secondarySystemGroupedBackground), in: RoundedRectangle(cornerRadius: 12))
    }

    private func load() async {
        guard host.terminalAccess else { return }
        host.createdError = nil
        do {
            try await host.loadHosts()
            loadError = nil
        } catch {
            loadError = RemoteError.describe(error)
        }
    }

    private func open(_ session: SessionInfo) {
        opened = OpenedScreen(session: session, control: canControl)
    }

    private func create() {
        guard !creating else { return }
        createError = nil
        Task {
            do {
                try await host.createTerminal(project: project.id)
            } catch {
                createError = RemoteError.describe(error)
            }
        }
    }

    private func openCreated() {
        guard let id = host.createdSession,
              let session = host.hostsInfo?.sessions.first(where: { $0.id == id }) else { return }
        host.createdSession = nil
        host.finishCreate()
        open(session)
    }
}

/// One session card in the project screen.
private struct SessionCard: View {
    let session: SessionInfo

    private var kindIcon: String {
        session.kind == "agent" ? "sparkles" : session.kind == "editor" ? "doc.text" : "terminal"
    }

    private var kindColor: Color {
        session.kind == "agent" ? .orange : session.kind == "editor" ? .gray : .blue
    }

    private var kindLabel: String {
        if session.kind == "agent" {
            return AgentName.display(session.agent ?? "agent")
        }
        return session.kind == "editor" ? "Editor" : "Shell"
    }

    private var stateLabel: String? {
        session.agentState?.replacingOccurrences(of: "_", with: " ")
    }

    private var waiting: Bool {
        stateLabel?.contains("waiting") == true
    }

    var body: some View {
        HStack(spacing: 10) {
            RoundedRectangle(cornerRadius: 9)
                .fill(kindColor.opacity(0.15))
                .frame(width: 32, height: 32)
                .overlay(
                    Image(systemName: kindIcon)
                        .font(.system(size: 14, weight: .semibold))
                        .foregroundStyle(kindColor)
                )
            VStack(alignment: .leading, spacing: 2) {
                Text(session.label)
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(.primary)
                    .lineLimit(1)
                HStack(spacing: 4) {
                    Text(kindLabel)
                    if let stateLabel {
                        Text("·")
                        Text(stateLabel)
                    }
                    if session.desktopAttached {
                        Text("·")
                        Image(systemName: "desktopcomputer")
                    }
                    if let controller = session.controller {
                        Text("·")
                        Label(controller, systemImage: "iphone")
                    }
                }
                .font(.caption)
                .foregroundStyle(.secondary)
                .lineLimit(1)
            }
            Spacer(minLength: 4)
            if session.viewOnly {
                StatusPill(text: "View only", color: .gray)
            } else if waiting {
                StatusPill(text: "Needs input", color: .orange)
            } else {
                StatusPill(text: "live", color: .green)
            }
            Image(systemName: "chevron.right")
                .font(.caption.weight(.semibold))
                .foregroundStyle(.tertiary)
        }
        .padding(11)
        .background(Color(uiColor: .secondarySystemGroupedBackground), in: RoundedRectangle(cornerRadius: 14))
        .overlay(
            RoundedRectangle(cornerRadius: 14)
                .strokeBorder(Color.primary.opacity(0.06))
        )
    }
}

/// A compact status pill used in lists and navigation bars.
struct StatusPill: View {
    let text: String
    var color: Color = .green

    var body: some View {
        Text(text)
            .font(.caption2.weight(.semibold))
            .foregroundStyle(color)
            .padding(.horizontal, 7)
            .padding(.vertical, 3)
            .background(color.opacity(0.16), in: Capsule())
    }
}
