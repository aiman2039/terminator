import SwiftUI
import UIKit

/// A pushed project screen, optionally with a tab, file and line.
struct ProjectRoute: Hashable {
    let projectId: String
    let tab: AppTab?
    let path: String?
    let line: Int?
}

/// The Projects tab: a computer switcher, then that computer's projects.
struct ProjectsView: View {
    @EnvironmentObject private var hosts: HostsModel
    @State private var path: [ProjectRoute] = []

    var body: some View {
        NavigationStack(path: $path) {
            Group {
                if let host = hosts.host(hosts.selected) ?? hosts.hosts.first {
                    ProjectHostScreen(host: host, path: $path).id(host.id)
                } else {
                    EmptyStateView(
                        icon: "desktopcomputer",
                        title: "No computer",
                        message: "Pair a computer to open projects."
                    )
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .background(Theme.groupedBackground)
                }
            }
            .navigationDestination(for: ProjectRoute.self) { route in
                if let host = hosts.host(hosts.selected) ?? hosts.hosts.first,
                   let info = host.hostsInfo,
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
    }
}

/// Observes one host so a block or host change rebuilds only this tab.
private struct ProjectHostScreen: View {
    @ObservedObject var host: HostClient
    @Binding var path: [ProjectRoute]

    var body: some View {
        if let block = host.pairing.blocked {
            BlockedView(host: host, block: block)
        } else {
            ProjectListView(host: host, path: $path)
        }
    }
}

/// Adds an existing folder on the computer as a local project.
private struct AddProjectSheet: View {
    @ObservedObject var host: HostClient
    var onAdded: (ProjectInfo?) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var path = ""
    @State private var busy = false
    @State private var error: String?
    @FocusState private var fieldFocused: Bool

    private var trimmedPath: String {
        path.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: Theme.Spacing.large) {
                    Text("Enter the path of a folder on \(host.name). Terminator adds it as a new project.")
                        .font(.subheadline)
                        .foregroundStyle(Theme.textSecondary)
                    VStack(alignment: .leading, spacing: 6) {
                        Text("Folder path")
                            .font(.footnote.weight(.semibold))
                            .foregroundStyle(Theme.textSecondary)
                        TextField("/Users/you/project", text: $path)
                            .font(.body.monospaced())
                            .textFieldStyle(.roundedBorder)
                            .focused($fieldFocused)
                            .textInputAutocapitalization(.never)
                            .autocorrectionDisabled()
                            .submitLabel(.done)
                            .onSubmit { create() }
                            .accessibilityLabel("Folder path")
                            .accessibilityHint("An absolute folder path on the computer.")
                    }
                    if let error {
                        InlineBanner(
                            text: error,
                            icon: "exclamationmark.triangle.fill",
                            tone: .danger,
                            dismiss: { self.error = nil }
                        )
                    }
                }
                .padding(Theme.Spacing.large)
            }
            .background(Theme.groupedBackground)
            .navigationTitle("New project")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                        .frame(minHeight: Theme.tapTarget)
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button {
                        create()
                    } label: {
                        if busy {
                            ProgressView()
                        } else {
                            Text("Add")
                        }
                    }
                    .disabled(busy || trimmedPath.isEmpty)
                    .frame(minHeight: Theme.tapTarget)
                }
            }
            .task {
                try? await Task.sleep(for: .milliseconds(180))
                fieldFocused = true
            }
        }
        .presentationDetents([.medium, .large])
        .presentationDragIndicator(.visible)
    }

    private func create() {
        guard !busy, !trimmedPath.isEmpty else { return }
        error = nil
        busy = true
        Task {
            do {
                let project = try await host.addProject(path: trimmedPath)
                busy = false
                if let project { Announce.say("\(project.name) added.") }
                onAdded(project)
                dismiss()
            } catch {
                busy = false
                self.error = RemoteError.describe(error)
            }
        }
    }
}

/// Projects of one computer, from `hosts_info`.
private struct ProjectListView: View {
    @ObservedObject var host: HostClient
    @Binding var path: [ProjectRoute]
    @EnvironmentObject private var hosts: HostsModel
    @EnvironmentObject private var links: LinkCoordinator
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var query = ""
    @State private var pinned: Set<String> = []
    @AppStorage(ProjectSort.defaultsKey) private var projectSortRaw = ProjectSort.computerOrder.rawValue
    @State private var error: String?
    @State private var showSettings = false
    @State private var showAddProject = false
    @State private var opened: OpenedScreen?

    private var pins: ProjectPins { ProjectPins(host: host.id) }
    private var projectSort: ProjectSort { ProjectSort(rawValue: projectSortRaw) ?? .computerOrder }
    private var trimmedQuery: String { query.trimmingCharacters(in: .whitespacesAndNewlines) }
    private var info: HostsInfo? { host.hostsInfo }

    var body: some View {
        List {
            if host.status != .online && host.status != .idle {
                Section {
                    ConnectionBanner(status: host.status, name: host.name, reconnect: { host.connect() })
                        .listRowInsets(EdgeInsets(top: 6, leading: 12, bottom: 6, trailing: 12))
                        .listRowBackground(Color.clear)
                }
            }
            if host.relayOutdated {
                Section {
                    InlineBanner(
                        text: RemoteError.updateRelayText,
                        icon: "arrow.up.circle.fill",
                        tone: .warning
                    )
                    .listRowInsets(EdgeInsets(top: 6, leading: 12, bottom: 6, trailing: 12))
                    .listRowBackground(Color.clear)
                }
            }
            if !host.terminalAccess {
                let managedOff = !ManagedPolicy.load().allowsTerminal
                Section {
                    Card {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(managedOff ? "Terminal access is managed" : "Terminal access is off")
                                .font(.subheadline.weight(.semibold))
                                .foregroundStyle(Theme.textPrimary)
                            Text(managedOff
                                ? "Your organization turned off terminal access on this iPhone."
                                : "Turn on Settings → Notifications → iPhone app → Allow terminal access on the computer, and give this iPhone View or Full control.")
                                .font(.footnote)
                                .foregroundStyle(Theme.textSecondary)
                        }
                    }
                    .listRowInsets(EdgeInsets(top: 6, leading: 12, bottom: 6, trailing: 12))
                    .listRowBackground(Color.clear)
                    .listRowSeparator(.hidden)
                }
            } else if let info {
                hostSummarySection(info: info)
                if host.terminalAccess && !host.canControl
                    && host.capabilities.contains(TermCapability.projectAdd) {
                    Section {
                        InlineBanner(
                            text: "View only. Turn on Full control for this iPhone on the computer to create projects.",
                            icon: "eye",
                            tone: .neutral
                        )
                        .listRowInsets(EdgeInsets(top: 6, leading: 12, bottom: 6, trailing: 12))
                        .listRowBackground(Color.clear)
                        .listRowSeparator(.hidden)
                    }
                }
                if let error {
                    Section {
                        InlineBanner(
                            text: error,
                            icon: "exclamationmark.triangle.fill",
                            tone: .danger,
                            actionTitle: "Retry",
                            action: { Task { await load() } }
                        )
                        .listRowInsets(EdgeInsets(top: 6, leading: 12, bottom: 6, trailing: 12))
                        .listRowBackground(Color.clear)
                    }
                }
                let visible = visibleProjects(info)
                let waiting = waitingSessions(info)
                let pinnedProjects = visible.filter { pinned.contains($0.id) }
                let otherProjects = visible.filter { !pinned.contains($0.id) }
                if !waiting.isEmpty {
                    Section {
                        ForEach(waiting) { item in
                            Button {
                                opened = OpenedScreen(session: item.session, control: host.canControl)
                            } label: {
                                SessionCard(session: item.session, projectName: item.project.name)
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
                            .listRowInsets(EdgeInsets(top: 5, leading: 12, bottom: 5, trailing: 12))
                            .listRowBackground(Color.clear)
                            .listRowSeparator(.hidden)
                        }
                    } header: {
                        SectionHeader(title: "Needs input", count: waiting.count)
                    }
                }
                if !pinnedProjects.isEmpty {
                    Section {
                        ForEach(pinnedProjects) { project in
                            projectRow(project, info: info)
                        }
                    } header: {
                        SectionHeader(title: "Pinned", count: pinnedProjects.count)
                    }
                }
                if !otherProjects.isEmpty {
                    Section {
                        ForEach(otherProjects) { project in
                            projectRow(project, info: info)
                        }
                    } header: {
                        SectionHeader(title: "Projects", count: otherProjects.count)
                    }
                }
                if visible.isEmpty {
                    Section {
                        if host.isLoadingHosts && info.projects.isEmpty {
                            HStack(spacing: 10) {
                                ProgressView()
                                Text("Loading projects…")
                                    .font(.subheadline)
                                    .foregroundStyle(Theme.textSecondary)
                            }
                            .padding(.vertical, 12)
                            .listRowBackground(Color.clear)
                        } else {
                            emptyProjectsState(info)
                        }
                    }
                }
                let missing = info.projects.filter(\.missing)
                if !missing.isEmpty {
                    Section {
                        ForEach(missing) { project in
                            MissingProjectRow(project: project)
                                .listRowInsets(EdgeInsets(top: 5, leading: 12, bottom: 5, trailing: 12))
                                .listRowBackground(Color.clear)
                                .listRowSeparator(.hidden)
                        }
                    } header: {
                        SectionHeader(title: "Missing folders", count: missing.count)
                    } footer: {
                        Text("Use Locate Folder or Remove Project in Terminator on the computer.")
                            .font(.footnote)
                            .foregroundStyle(Theme.textSecondary)
                    }
                }
            } else if let error {
                Section {
                    ErrorStateView(
                        title: "Projects did not load",
                        message: error,
                        retryTitle: "Try again",
                        retry: { Task { await load() } }
                    )
                    .frame(minHeight: 220)
                    .listRowBackground(Color.clear)
                    .listRowSeparator(.hidden)
                }
            } else {
                Section {
                    HStack(spacing: 10) {
                        ProgressView()
                        Text("Loading projects…")
                            .font(.subheadline)
                            .foregroundStyle(Theme.textSecondary)
                    }
                    .padding(.vertical, 12)
                    .listRowBackground(Color.clear)
                }
            }
        }
        .listStyle(.insetGrouped)
        .background(Theme.groupedBackground)
        .navigationTitle("Projects")
        .searchable(
            text: $query,
            placement: .navigationBarDrawer(displayMode: .always),
            prompt: "Search projects"
        )
        .refreshable { await load() }
        .task { pinned = pins.all() }
        .task(id: host.status) { if host.status == .online { await load() } }
        .task(id: host.terminalAccess) { if host.status == .online { await load() } }
        .task(id: hosts.pendingLinkRoute) { await handlePendingRoute() }
        .onChange(of: host.hostsInfo) { _, _ in takePendingRoute() }
        .toolbar {
            if hosts.hosts.count > 1 {
                ToolbarItem(placement: .principal) {
                    Menu {
                        ForEach(hosts.hosts) { item in
                            Button {
                                hosts.selected = item.id
                            } label: {
                                if item.id == host.id {
                                    Label(item.name, systemImage: "checkmark")
                                } else {
                                    Text(item.name)
                                }
                            }
                        }
                    } label: {
                        HStack(spacing: 4) {
                            Text(host.name)
                                .font(.headline)
                            Image(systemName: "chevron.down")
                                .font(.caption.weight(.semibold))
                        }
                        .frame(minHeight: Theme.tapTarget)
                    }
                    .accessibilityLabel("Computer, \(host.name)")
                    .accessibilityHint("Changes the computer shown.")
                }
            }
            ToolbarItem(placement: .topBarTrailing) {
                Menu {
                    ForEach(ProjectSort.allCases) { option in
                        Button {
                            projectSortRaw = option.rawValue
                            Announce.say("Sorted by \(option.title).")
                        } label: {
                            if option == projectSort {
                                Label(option.title, systemImage: "checkmark")
                            } else {
                                Text(option.title)
                            }
                        }
                    }
                } label: {
                    Image(systemName: "arrow.up.arrow.down")
                        .frame(minWidth: Theme.tapTarget, minHeight: Theme.tapTarget)
                }
                .accessibilityLabel("Sort projects")
                .accessibilityValue(projectSort.title)
                .accessibilityHint("Changes the project order.")
            }
            ToolbarItem(placement: .topBarTrailing) {
                if host.canAddProject {
                    Button { showAddProject = true } label: {
                        Image(systemName: "plus")
                            .frame(minWidth: Theme.tapTarget, minHeight: Theme.tapTarget)
                    }
                    .accessibilityLabel("New project")
                    .accessibilityHint("Adds a folder on the computer as a project.")
                }
            }
            ToolbarItem(placement: .topBarTrailing) {
                Button { showSettings = true } label: {
                    Image(systemName: "gearshape")
                        .frame(minWidth: Theme.tapTarget, minHeight: Theme.tapTarget)
                }
                .accessibilityLabel("Settings")
            }
        }
        .sheet(isPresented: $showSettings) {
            SettingsView()
                .environmentObject(hosts)
                .environmentObject(links)
        }
        .sheet(isPresented: $showAddProject) {
            AddProjectSheet(host: host) { project in
                if let project {
                    path = [ProjectRoute(projectId: project.id, tab: nil, path: nil, line: nil)]
                }
            }
        }
        .fullScreenCover(item: $opened) { screen in
            SessionScreen(host: host, opened: screen)
                .id(screen.id)
        }
    }

    private func waitingSessions(_ info: HostsInfo) -> [WaitingSessionItem] {
        visibleProjects(info).flatMap { project in
            host.liveSessions(project: project.id)
                .filter { SessionStatePresentation.isWaiting($0) }
                .map { WaitingSessionItem(project: project, session: $0) }
        }
    }

    private func hostSummarySection(info: HostsInfo) -> some View {
        Section {
            HStack(spacing: 10) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(host.name)
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(Theme.textPrimary)
                    Text(projectCount(info))
                        .font(.caption)
                        .foregroundStyle(Theme.textSecondary)
                }
                Spacer(minLength: 6)
                if host.isLoadingHosts {
                    ProgressView().controlSize(.small)
                        .accessibilityLabel("Refreshing")
                }
                StatusBadge(
                    text: host.status == .online ? "Online" : "Connecting",
                    icon: host.status == .online ? "wifi" : "antenna.radiowaves.left.and.right",
                    tone: host.status == .online ? .success : .neutral
                )
            }
            .padding(.vertical, 4)
            .accessibilityElement(children: .combine)
            .listRowBackground(Color.clear)
        }
    }

    @ViewBuilder
    private func emptyProjectsState(_ info: HostsInfo) -> some View {
        if trimmedQuery.isEmpty && info.projects.isEmpty && host.canAddProject {
            EmptyStateView(
                icon: "folder",
                title: "No projects",
                message: "Add a folder on the computer to create your first project.",
                actionTitle: "New project",
                action: { showAddProject = true }
            )
            .listRowBackground(Color.clear)
            .listRowSeparator(.hidden)
        } else {
            EmptyStateView(
                icon: trimmedQuery.isEmpty ? "folder" : "magnifyingglass",
                title: trimmedQuery.isEmpty ? "No projects" : "No matches",
                message: trimmedQuery.isEmpty
                    ? (info.projects.isEmpty
                        ? "This computer has no projects."
                        : "No projects with an available folder.")
                    : "No project matches “\(trimmedQuery)”.",
                actionTitle: trimmedQuery.isEmpty ? nil : "Clear search",
                action: trimmedQuery.isEmpty ? nil : { query = "" }
            )
            .listRowBackground(Color.clear)
            .listRowSeparator(.hidden)
        }
    }

    @ViewBuilder
    private func projectRow(_ project: ProjectInfo, info: HostsInfo) -> some View {
        let sessions = host.liveSessions(project: project.id)
        HStack(spacing: 4) {
            NavigationLink(value: ProjectRoute(projectId: project.id, tab: nil, path: nil, line: nil)) {
                ProjectCard(project: project, sessions: sessions)
            }
            .buttonStyle(PressableButtonStyle())
            .contextMenu {
                Button {
                    togglePin(project)
                } label: {
                    Label(pinned.contains(project.id) ? "Unpin" : "Pin", systemImage: pinned.contains(project.id) ? "pin.slash" : "pin")
                }
                Button {
                    LocalPasteboard.string = project.name
                    Announce.say("Project name copied.")
                } label: {
                    Label("Copy name", systemImage: "doc.on.doc")
                }
            }
            Button { togglePin(project) } label: {
                Image(systemName: pinned.contains(project.id) ? "pin.fill" : "pin")
                    .font(.subheadline)
                    .foregroundStyle(pinned.contains(project.id) ? Theme.accent : Theme.textSecondary)
                    .frame(minWidth: Theme.tapTarget, minHeight: Theme.tapTarget)
                    .contentShape(Rectangle())
            }
            .buttonStyle(PressableButtonStyle())
            .accessibilityLabel(pinned.contains(project.id) ? "Unpin \(project.name)" : "Pin \(project.name)")
            .accessibilityAddTraits(pinned.contains(project.id) ? .isSelected : [])
        }
        .listRowInsets(EdgeInsets(top: 5, leading: 12, bottom: 5, trailing: 8))
        .listRowBackground(Color.clear)
        .listRowSeparator(.hidden)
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
        return ProjectSorting.sort(filtered, pinned: pinned, by: projectSort)
    }

    private func togglePin(_ project: ProjectInfo) {
        let update = { pinned = pins.toggle(project.id) }
        if reduceMotion {
            update()
        } else {
            withAnimation { update() }
        }
        Announce.say(pinned.contains(project.id) ? "\(project.name) pinned." : "\(project.name) unpinned.")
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
        guard let route = hosts.pendingLinkRoute,
              case .project = route.destination
        else { return }
        if host.terminalAccess && host.hostsInfo == nil {
            do {
                try await host.loadHosts()
            } catch {
                hosts.pendingLinkRoute = nil
                hosts.routeError = RemoteError.describe(error)
                return
            }
        }
        takePendingRoute()
    }

    private func takePendingRoute() {
        guard let route = hosts.pendingLinkRoute,
              case let .project(id, tab, filePath, line) = route.destination
        else { return }
        guard route.room == nil || route.room == host.id else { return }
        guard let info = host.hostsInfo else { return }
        guard info.projects.contains(where: { $0.id == id }) else {
            hosts.pendingLinkRoute = nil
            hosts.routeError = "This project is not on the computer."
            return
        }
        hosts.pendingLinkRoute = nil
        path = [ProjectRoute(projectId: id, tab: tab, path: filePath, line: line)]
    }
}

/// One waiting session shown at the root of the Projects tab.
private struct WaitingSessionItem: Identifiable {
    let project: ProjectInfo
    let session: SessionInfo
    var id: String { session.id }
}

/// One project card on the Projects tab.
private struct ProjectCard: View {
    let project: ProjectInfo
    let sessions: [SessionInfo]

    private var waiting: Int {
        sessions.filter(SessionStatePresentation.isWaiting).count
    }

    private var active: Int { max(0, sessions.count - waiting) }

    var body: some View {
        HStack(alignment: .top, spacing: 11) {
            ProjectIcon(name: project.name)
            VStack(alignment: .leading, spacing: 4) {
                Text(project.name)
                    .font(.headline)
                    .foregroundStyle(Theme.textPrimary)
                    .lineLimit(2)
                Text(sessions.isEmpty ? "No open terminals" : "\(sessions.count) open terminal\(sessions.count == 1 ? "" : "s")")
                    .font(.caption)
                    .foregroundStyle(Theme.textSecondary)
                    .lineLimit(2)
                if !sessions.isEmpty {
                    ViewThatFits(in: .horizontal) {
                        HStack(spacing: 6) { badges }
                        VStack(alignment: .leading, spacing: 4) { badges }
                    }
                }
            }
            Spacer(minLength: 4)
            Image(systemName: "chevron.right")
                .font(.caption.weight(.semibold))
                .foregroundStyle(Theme.textTertiary)
                .accessibilityHidden(true)
        }
        .padding(12)
        .frame(minHeight: Theme.tapTarget)
        .background(Theme.surface, in: RoundedRectangle(cornerRadius: Theme.Radius.card, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: Theme.Radius.card, style: .continuous)
                .strokeBorder(Theme.cardBorder, lineWidth: 1)
        )
        .accessibilityElement(children: .combine)
        .accessibilityLabel(projectAccessibilityLabel)
        .accessibilityHint("Opens the project and its open terminals.")
    }

    @ViewBuilder private var badges: some View {
        if waiting > 0 {
            StatusBadge(text: "\(waiting) needs input", icon: "hand.raised.fill", tone: .warning)
        }
        if active > 0 {
            StatusBadge(text: "\(active) active", icon: "play.fill", tone: .success)
        }
    }

    private var projectAccessibilityLabel: String {
        var parts = [project.name]
        parts.append(sessions.isEmpty ? "No open terminals" : "\(sessions.count) open terminals")
        if waiting > 0 { parts.append("\(waiting) needs input") }
        if active > 0 { parts.append("\(active) active") }
        return parts.joined(separator: ", ")
    }
}

/// A missing project folder row with a plain state label.
private struct MissingProjectRow: View {
    let project: ProjectInfo

    var body: some View {
        Card(padding: 12) {
            HStack(spacing: 10) {
                ProjectIcon(name: project.name)
                    .opacity(0.6)
                VStack(alignment: .leading, spacing: 3) {
                    Text(project.name)
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(Theme.textPrimary)
                        .lineLimit(1)
                    StatusBadge(text: "Folder not found", icon: "folder.badge.questionmark", tone: .warning)
                }
                Spacer(minLength: 4)
            }
        }
        .contextMenu {
            Button {
                LocalPasteboard.string = project.name
                Announce.say("Project name copied.")
            } label: {
                Label("Copy name", systemImage: "doc.on.doc")
            }
        }
        .accessibilityElement(children: .combine)
        .accessibilityLabel("\(project.name). Folder not found on the computer.")
    }
}

/// A stable colored square with the project's first letter.
private struct ProjectIcon: View {
    let name: String
    @ScaledMetric(relativeTo: .headline) private var size: CGFloat = 36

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
        RoundedRectangle(cornerRadius: 10, style: .continuous)
            .fill(color)
            .frame(width: size, height: size)
            .overlay(
                Text(String(name.first ?? "?").uppercased())
                    .font(.headline.weight(.heavy))
                    .foregroundStyle(Color.white)
            )
            .accessibilityHidden(true)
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
    @State private var tab: AppTab
    @State private var initialFile: InitialFileTarget?
    @State private var opened: OpenedScreen?
    @State private var createError: String?
    @State private var loadError: String?
    @State private var showErrorDismissed = false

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
        _initialFile = State(initialValue: initialPath.flatMap { path in
            host.canReview ? InitialFileTarget(path: path, line: initialLine) : nil
        })
    }

    /// The button stays busy until `term_created` arrives or the request fails.
    private var creating: Bool { host.createPending }

    private var info: HostsInfo? { host.hostsInfo }
    private var canControl: Bool { host.canControl }
    private var sessions: [SessionInfo] {
        host.liveSessions(project: project.id)
    }
    private var needsInput: [SessionInfo] {
        sessions.filter(SessionStatePresentation.isWaiting)
    }
    private var otherSessions: [SessionInfo] {
        sessions.filter { !SessionStatePresentation.isWaiting($0) }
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
                .padding(.horizontal, Theme.Spacing.large)
                .padding(.vertical, 8)
                .background(Theme.groupedBackground)
            }
            switch tab {
            case .sessions:
                sessionsContent
            case .changes:
                ScrollView {
                    ReviewChangesView(host: host, project: project)
                        .padding(.horizontal, Theme.Spacing.large)
                        .padding(.vertical, 10)
                }
                .background(Theme.groupedBackground)
            case .files:
                ScrollView {
                    ReviewFilesView(host: host, project: project)
                        .padding(.horizontal, Theme.Spacing.large)
                        .padding(.vertical, 10)
                }
                .background(Theme.groupedBackground)
            }
        }
        .background(Theme.groupedBackground)
        .navigationTitle(project.name)
        .navigationBarTitleDisplayMode(.inline)
        .task { openCreated() }
        .task(id: host.status) {
            if host.status == .online { await load() }
            openCreated()
        }
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                StatusBadge(
                    text: canControl ? "Full control" : "View only",
                    icon: canControl ? "lock.open.fill" : "eye",
                    tone: canControl ? .success : .neutral
                )
            }
        }
        .fullScreenCover(item: $opened) { screen in
            SessionScreen(host: host, opened: screen)
                .id(screen.id)
        }
        .navigationDestination(item: $initialFile) { target in
            if host.canReview {
                ReviewFileScreen(
                    host: host,
                    project: project,
                    path: target.path,
                    line: target.line,
                    initialMode: .file
                )
            } else {
                ReviewAccessCard(host: host).padding()
            }
        }
        .onChange(of: host.createdSession) { _, _ in openCreated() }
        .onChange(of: host.hostsInfo) { _, _ in openCreated() }
        .onChange(of: host.canReview) { _, allowed in
            if !allowed {
                initialFile = nil
                opened = nil
            }
        }
        .onChange(of: host.reviewPolicyEpoch) { _, _ in
            if !host.canReview {
                initialFile = nil
                opened = nil
            }
        }
    }

    private var sessionsContent: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 10) {
                if host.status != .online && host.status != .idle {
                    ConnectionBanner(status: host.status, name: host.name, reconnect: { host.connect() })
                }
                if host.relayOutdated {
                    InlineBanner(text: RemoteError.updateRelayText, icon: "arrow.up.circle.fill", tone: .warning)
                }
                if !host.terminalAccess {
                    let managedOff = !ManagedPolicy.load().allowsTerminal
                    InlineBanner(
                        text: managedOff
                            ? "Terminal access is disabled by your organization."
                            : "Terminal access is off. Turn on Settings → Notifications → iPhone app → Allow terminal access on the computer, and give this iPhone View or Full control.",
                        icon: "lock.fill",
                        tone: .neutral
                    )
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
                            }
                        }
                        .buttonStyle(PrimaryButtonStyle(fullWidth: true))
                        .disabled(creating)
                        .accessibilityHint("Creates a new shell in this project and opens it.")
                        Text("Creates a new shell in \(project.name) and opens it.")
                            .font(.caption)
                            .foregroundStyle(Theme.textSecondary)
                            .frame(maxWidth: .infinity, alignment: .center)
                    } else {
                        InlineBanner(
                            text: "View only. Turn on Full control for this iPhone on the computer to create terminals.",
                            icon: "eye",
                            tone: .neutral
                        )
                    }
                    if let message = createError ?? host.createdError {
                        InlineBanner(
                            text: message,
                            icon: "exclamationmark.triangle.fill",
                            tone: .danger,
                            dismiss: {
                                createError = nil
                                host.createdError = nil
                            }
                        )
                    }
                    if let loadError, !showErrorDismissed {
                        InlineBanner(
                            text: loadError,
                            icon: "exclamationmark.triangle.fill",
                            tone: .danger,
                            actionTitle: "Retry",
                            action: { Task { await load() } },
                            dismiss: { showErrorDismissed = true }
                        )
                    }
                    if host.isLoadingHosts && sessions.isEmpty {
                        HStack(spacing: 10) {
                            ProgressView()
                            Text("Loading sessions…")
                                .font(.subheadline)
                                .foregroundStyle(Theme.textSecondary)
                        }
                        .padding(.vertical, 8)
                    }
                    if sessions.isEmpty {
                        if loadError == nil && !host.isLoadingHosts {
                            EmptyStateView(
                                icon: "terminal",
                                title: "No open terminals",
                                message: canControl
                                    ? "Create a terminal to start a shell in this project."
                                    : "Open a terminal on the computer to see it here."
                            )
                            .background(Theme.surface, in: RoundedRectangle(cornerRadius: Theme.Radius.card, style: .continuous))
                        }
                    } else {
                        if !needsInput.isEmpty {
                            SectionHeader(title: "Needs input", count: needsInput.count)
                                .padding(.top, 6)
                            ForEach(needsInput) { session in
                                sessionButton(session)
                            }
                        }
                        if !otherSessions.isEmpty {
                            SectionHeader(title: "Open terminals", count: otherSessions.count)
                                .padding(.top, 6)
                            ForEach(otherSessions) { session in
                                sessionButton(session)
                            }
                        }
                        if host.isLoadingHosts {
                            HStack(spacing: 8) {
                                ProgressView().controlSize(.small)
                                Text("Refreshing sessions…")
                                    .font(.caption)
                                    .foregroundStyle(Theme.textSecondary)
                            }
                            .frame(maxWidth: .infinity)
                        }
                    }
                }
            }
            .padding(.horizontal, Theme.Spacing.large)
            .padding(.vertical, 10)
        }
        .refreshable { await load() }
    }

    @ViewBuilder
    private func sessionButton(_ session: SessionInfo) -> some View {
        Button { open(session) } label: {
            SessionCard(session: session)
        }
        .buttonStyle(PressableButtonStyle())
        .contextMenu {
            Button { open(session) } label: { Label("Open", systemImage: "arrow.up.right.square") }
            Button {
                LocalPasteboard.string = session.label
                Announce.say("Session label copied.")
            } label: {
                Label("Copy label", systemImage: "doc.on.doc")
            }
        }
    }

    private func load() async {
        guard host.terminalAccess else { return }
        host.createdError = nil
        do {
            try await host.loadHosts()
            loadError = nil
            showErrorDismissed = false
        } catch {
            loadError = RemoteError.describe(error)
            showErrorDismissed = false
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
                Announce.say(createError ?? "")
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

/// One session card in the project screen and in the Projects root.
private struct SessionCard: View {
    let session: SessionInfo
    var projectName: String? = nil

    private var kindIcon: String {
        session.kind == "agent" ? "sparkles" : session.kind == "editor" ? "doc.text" : "terminal"
    }

    private var kindTone: Tone {
        session.kind == "agent" ? .warning : session.kind == "editor" ? .neutral : .info
    }

    private var kindLabel: String {
        if session.kind == "agent" {
            return AgentName.display(session.agent ?? "agent")
        }
        return session.kind == "editor" ? "Editor" : "Shell"
    }

    private var badge: SessionBadge {
        SessionStatePresentation.badge(for: session)
    }

    private var badgeTone: Tone {
        switch badge.tone {
        case .success: return .success
        case .warning: return .warning
        case .danger: return .danger
        case .info: return .info
        case .neutral: return .neutral
        }
    }

    private var detailsText: String {
        var parts = [kindLabel]
        if let projectName, !projectName.isEmpty { parts.append(projectName) }
        if session.desktopAttached { parts.append("On desktop") }
        if let controller = session.controller { parts.append("Phone: \(controller)") }
        if let ago = session.updatedAgo() { parts.append(ago) }
        return parts.joined(separator: " · ")
    }

    private var activityLine: String? {
        guard let activity = session.activity?.trimmingCharacters(in: .whitespacesAndNewlines),
              !activity.isEmpty else { return nil }
        return activity
    }

    var body: some View {
        ViewThatFits(in: .horizontal) {
            HStack(alignment: .top, spacing: 10) {
                icon
                details
                Spacer(minLength: 4)
                statusBadge
                chevron
            }
            VStack(alignment: .leading, spacing: 8) {
                HStack(alignment: .top, spacing: 10) {
                    icon
                    details
                    Spacer(minLength: 4)
                    chevron
                }
                statusBadge
            }
        }
        .padding(11)
        .frame(minHeight: Theme.tapTarget)
        .background(Theme.surface, in: RoundedRectangle(cornerRadius: Theme.Radius.card, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: Theme.Radius.card, style: .continuous)
                .strokeBorder(Theme.cardBorder, lineWidth: 1)
        )
        .accessibilityElement(children: .combine)
        .accessibilityLabel(accessibilityText)
        .accessibilityHint("Opens the session. Face ID is required.")
    }

    private var icon: some View {
        RoundedRectangle(cornerRadius: 9, style: .continuous)
            .fill(kindTone.background)
            .frame(width: 34, height: 34)
            .overlay(
                Image(systemName: kindIcon)
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(kindTone.foreground)
            )
            .accessibilityHidden(true)
    }

    private var details: some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(session.label)
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(Theme.textPrimary)
                .lineLimit(2)
            if let activityLine {
                Text(activityLine)
                    .font(.caption.monospaced())
                    .foregroundStyle(Theme.textSecondary)
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .padding(.horizontal, 6)
                    .padding(.vertical, 2)
                    .background(Theme.codeBackground, in: RoundedRectangle(cornerRadius: Theme.Radius.badge, style: .continuous))
            }
            Text(detailsText)
                .font(.caption)
                .foregroundStyle(Theme.textSecondary)
                .lineLimit(2)
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    private var statusBadge: some View {
        StatusBadge(text: badge.text, icon: badge.icon, tone: badgeTone)
    }

    private var chevron: some View {
        Image(systemName: "chevron.right")
            .font(.caption.weight(.semibold))
            .foregroundStyle(Theme.textTertiary)
            .accessibilityHidden(true)
    }

    private var accessibilityText: String {
        var parts = [session.label, kindLabel]
        if let projectName, !projectName.isEmpty { parts.append(projectName) }
        if session.viewOnly || session.agentState != nil {
            parts.append(badge.text)
        }
        if session.desktopAttached { parts.append("Attached to desktop") }
        if let controller = session.controller { parts.append("Controlled by \(controller)") }
        if let activityLine { parts.append(activityLine) }
        if let ago = session.updatedAgo() {
            parts.append(ago == "now" ? "Updated just now" : "Updated \(ago) ago")
        }
        return parts.joined(separator: ", ")
    }
}


