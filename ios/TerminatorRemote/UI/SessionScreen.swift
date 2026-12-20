import Combine
import SwiftUI

/// Loads the chat and terminal streams of one session. Each pane has its own
/// generation-guarded tracker and task: switching panes starts or reuses that
/// pane's own load and never waits on the other pane.
@MainActor
final class SessionLoader: ObservableObject {
    @Published private(set) var chatTracker = PaneLoadTracker()
    @Published private(set) var terminalTracker = PaneLoadTracker()
    @Published private(set) var chat: ChatModel?
    @Published private(set) var terminal: TerminalModel?
    /// The open chat's agent state, republished so the title badge follows it.
    @Published private(set) var chatAgentState: String?
    private var chatStateWatch: AnyCancellable?

    private let host: HostClient
    private let session: SessionInfo
    private let control: Bool
    private var chatTask: Task<Void, Never>?
    private var terminalTask: Task<Void, Never>?

    init(host: HostClient, opened: OpenedScreen) {
        self.host = host
        session = opened.session
        control = opened.control
    }

    var canControl: Bool {
        control && host.canControl
    }

    var fullControl: Bool {
        canControl && !session.viewOnly
    }

    func ensureChat(force: Bool = false) {
        guard chatTracker.needsLoad(hasModel: chat != nil, force: force) else { return }
        let generation = chatTracker.begin()
        chatTask?.cancel()
        chatTask = Task { @MainActor [weak self] in
            guard let self else { return }
            do {
                let model = try await self.host.openChat(self.session) { [weak self] stage in
                    self?.chatTracker.advance(to: stage, generation: generation)
                }
                guard !self.chatTracker.isStale(generation: generation) else {
                    model.close()
                    return
                }
                self.chat = model
                self.chatStateWatch = model.$store.map(\.agentState).removeDuplicates()
                    .sink { [weak self] state in self?.chatAgentState = state }
                self.chatTracker.succeed(generation: generation)
                self.chatTask = nil
            } catch {
                guard !self.chatTracker.isStale(generation: generation) else { return }
                self.chatTracker.fail(generation: generation, message: RemoteError.describe(error))
                self.chatTask = nil
            }
        }
    }

    func ensureTerminal(take: Bool = false, force: Bool = false) {
        // Reuse a load that is already in flight; only Try again or Take
        // control (force) starts another open.
        if terminalTracker.isLoading { return }
        guard terminalTracker.needsLoad(hasModel: terminal != nil, force: take || force) else { return }
        let generation = terminalTracker.begin()
        terminalTask?.cancel()
        terminalTask = Task { @MainActor [weak self] in
            guard let self else { return }
            do {
                let opened = try await self.host.openTerminal(
                    self.session,
                    control: self.canControl,
                    take: take
                ) { [weak self] stage in
                    self?.terminalTracker.advance(to: stage, generation: generation)
                }
                guard !self.terminalTracker.isStale(generation: generation) else {
                    opened.close()
                    return
                }
                let previous = self.terminal
                self.terminal = opened
                self.terminalTracker.succeed(generation: generation)
                self.terminalTask = nil
                if previous !== opened { previous?.close() }
            } catch {
                guard !self.terminalTracker.isStale(generation: generation) else { return }
                self.terminalTracker.fail(generation: generation, message: RemoteError.describe(error))
                self.terminalTask = nil
            }
        }
    }

    func retryChat() {
        ensureChat(force: true)
    }

    func retryTerminal(take: Bool = false) {
        ensureTerminal(take: take, force: true)
    }

    func close() {
        chatTracker.reset()
        terminalTracker.reset()
        chatTask?.cancel()
        terminalTask?.cancel()
        chatTask = nil
        terminalTask = nil
        chatStateWatch = nil
        let openChat = chat
        let openTerminal = terminal
        chat = nil
        terminal = nil
        openChat?.close()
        openTerminal?.close()
    }
}

/// One session full screen: its agent chat, its live terminal, or the Reader
/// (the same content as selectable, searchable text). Each open signs a fresh
/// message bound to this connection with the app's Face ID approval.
struct SessionScreen: View {
    enum Pane: String, CaseIterable, Identifiable {
        case chat = "Chat"
        case terminal = "Terminal"
        case reader = "Reader"
        var id: String { rawValue }
    }

    @ObservedObject var host: HostClient
    let opened: OpenedScreen
    @Environment(\.dismiss) private var dismiss
    @Environment(\.colorScheme) private var systemScheme
    @EnvironmentObject private var links: LinkCoordinator
    @StateObject private var loader: SessionLoader
    @StateObject private var readerController = ReaderController()
    @State private var pane: Pane
    @State private var readerStyle: ReaderStyle
    @State private var showReaderStyle = false

    init(host: HostClient, opened: OpenedScreen) {
        self.host = host
        self.opened = opened
        _loader = StateObject(wrappedValue: SessionLoader(host: host, opened: opened))
        _pane = State(initialValue: opened.session.chat ? .chat : .terminal)
        _readerStyle = State(initialValue: ReaderStyle.load(opened.session.chat ? .chat : .terminal))
    }

    private var readerKind: ReaderStyle.Kind { opened.session.chat ? .chat : .terminal }
    private var panes: [Pane] { opened.session.chat ? Pane.allCases : [.terminal, .reader] }
    /// Color scheme of the picker and nav bar: dark over the terminal, the
    /// reader palette's own scheme in Reader, else the system's.
    private var chromeScheme: ColorScheme {
        switch pane {
        case .terminal: return .dark
        case .reader: return ReaderColors.of(readerStyle.palette).scheme ?? systemScheme
        case .chat: return systemScheme
        }
    }

    /// The session as the computer reports it now, for its live state.
    private var liveSession: SessionInfo {
        host.hostsInfo?.sessions.first { $0.id == opened.session.id } ?? opened.session
    }

    private var stateBadge: SessionBadge? {
        let session = liveSession
        guard session.kind == "agent" || session.agentState != nil else { return nil }
        if loader.chat != nil, let state = loader.chatAgentState, state != session.agentState {
            return SessionStatePresentation.badge(for: session.withAgentState(state))
        }
        return SessionStatePresentation.badge(for: session)
    }

    var body: some View {
        NavigationStack {
            VStack(spacing: 0) {
                VStack(spacing: 0) {
                    Picker("View", selection: $pane) {
                        ForEach(panes) { Text($0.rawValue).tag($0) }
                    }
                    .pickerStyle(.segmented)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 6)
                    .accessibilityHint("Chat shows the agent conversation. Terminal shows the live terminal. Reader shows the text to read, select and search.")
                    statusLine
                }
                .background(paneBackground)
                .colorScheme(chromeScheme)
                content
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
            .background(paneBackground)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarLeading) {
                    Button { close() } label: {
                        Image(systemName: "chevron.left")
                            .font(.body.weight(.semibold))
                            .frame(minWidth: Theme.tapTarget, minHeight: Theme.tapTarget)
                    }
                    .accessibilityLabel("Close session")
                }
                ToolbarItem(placement: .principal) { titleView }
                ToolbarItemGroup(placement: .topBarTrailing) {
                    if pane == .reader { readerToolbar }
                }
            }
            .toolbarBackground(paneBackground, for: .navigationBar)
            .toolbarColorScheme(chromeScheme, for: .navigationBar)
            .toolbarBackground(.visible, for: .navigationBar)
            .sheet(isPresented: $showReaderStyle) {
                ReaderStyleSheet(style: $readerStyle, kind: readerKind)
            }
        }
        .task(id: pane) {
            switch pane {
            case .chat: loader.ensureChat()
            case .terminal: loader.ensureTerminal()
            case .reader:
                if opened.session.chat { loader.ensureChat() } else { loader.ensureTerminal() }
            }
        }
        .onChange(of: readerStyle) { _, style in style.save(readerKind) }
        .onDisappear { loader.close() }
    }

    private var paneBackground: Color {
        switch pane {
        case .terminal: return Theme.terminalBackground
        case .reader: return ReaderColors.of(readerStyle.palette).swiftUIBackground
        case .chat: return Theme.groupedBackground
        }
    }

    // MARK: Header

    private var titleView: some View {
        VStack(spacing: 1) {
            Text(opened.session.label)
                .font(.headline)
                .lineLimit(1)
            HStack(spacing: 5) {
                if !opened.session.project.isEmpty {
                    Text(opened.session.project).lineLimit(1)
                }
                if let badge = stateBadge {
                    if !opened.session.project.isEmpty { Text("·") }
                    Image(systemName: badge.icon)
                        .foregroundStyle(Tone(badge.tone).foreground)
                        .accessibilityHidden(true)
                    Text(badge.text)
                        .foregroundStyle(Tone(badge.tone).foreground)
                        .fontWeight(.semibold)
                        .lineLimit(1)
                }
                Image(systemName: loader.fullControl ? "lock.open.fill" : "eye")
                    .foregroundStyle(loader.fullControl ? Theme.success : Theme.textSecondary)
                    .accessibilityHidden(true)
            }
            .font(.caption)
            .foregroundStyle(.secondary)
        }
        .accessibilityElement(children: .combine)
        .accessibilityLabel(accessibilityTitle)
    }

    private var accessibilityTitle: String {
        var parts = [opened.session.label]
        if !opened.session.project.isEmpty { parts.append(opened.session.project) }
        if let badge = stateBadge { parts.append(badge.text) }
        parts.append(loader.fullControl ? "Full control" : "View only")
        return parts.joined(separator: ", ")
    }

    /// One status line at a time: the connection while it is down (nothing
    /// can be answered then), else a waiting permission request.
    @ViewBuilder private var statusLine: some View {
        if host.status != .online && host.status != .idle {
            ConnectionBanner(status: host.status, name: host.name, reconnect: { host.connect() })
                .padding(.horizontal, 12)
                .padding(.bottom, 6)
        } else {
            PermissionBanner(host: host, sessionId: opened.session.id)
        }
    }

    @ViewBuilder private var readerToolbar: some View {
        Button { showReaderStyle = true } label: {
            Image(systemName: "textformat.size")
                .frame(minWidth: Theme.tapTarget, minHeight: Theme.tapTarget)
        }
        .accessibilityLabel("Reader display")
        .accessibilityHint("Text size, wrapping, font and theme.")
        Menu {
            Button { readerController.find() } label: { Label("Find", systemImage: "magnifyingglass") }
            Button { readerController.scrollToTop() } label: { Label("Go to Top", systemImage: "arrow.up.to.line") }
            Button { readerController.scrollToBottom() } label: { Label("Go to Newest", systemImage: "arrow.down.to.line") }
            Divider()
            Button { copyReader() } label: { Label("Copy All Text", systemImage: "doc.on.doc") }
            Button {
                readerStyle.wrap.toggle()
                Announce.say(readerStyle.wrap ? "Wrapping on." : "Wrapping off.")
            } label: {
                Label(readerStyle.wrap ? "Don't Wrap Lines" : "Wrap Lines", systemImage: "text.word.spacing")
            }
        } label: {
            Image(systemName: "ellipsis.circle")
                .frame(minWidth: Theme.tapTarget, minHeight: Theme.tapTarget)
        }
        .accessibilityLabel("Reader actions")
    }

    private func copyReader() {
        let text = readerController.allText()
        guard !text.isEmpty else {
            links.showToast("No text to copy.")
            return
        }
        UIPasteboard.general.setItems(
            [[UIPasteboard.typeAutomatic: text]],
            options: [UIPasteboard.OptionsKey.localOnly: true]
        )
        Announce.say("Text copied.")
        links.showToast("Copied.")
    }

    /// Terminal and terminal Reader share one branch, so switching between
    /// them keeps the same live terminal view and its state.
    @ViewBuilder private var content: some View {
        if pane == .chat {
            chatContent
        } else if pane == .reader && opened.session.chat {
            chatReaderContent
        } else {
            terminalContent.colorScheme(chromeScheme)
        }
    }

    // MARK: Chat pane

    @ViewBuilder private var chatContent: some View {
        if let chat = loader.chat {
            VStack(spacing: 0) {
                chatFailureBanner
                ChatView(model: chat, host: host, canSend: loader.fullControl)
            }
        } else {
            chatPlaceholder
        }
    }

    @ViewBuilder private var chatReaderContent: some View {
        if let chat = loader.chat {
            VStack(spacing: 0) {
                chatFailureBanner
                ChatReaderView(
                    model: chat,
                    project: opened.session.project,
                    room: host.id,
                    style: $readerStyle,
                    controller: readerController
                )
                .environment(\.openURL, links.openURLAction(project: opened.session.project, room: host.id))
            }
        } else {
            chatPlaceholder
        }
    }

    @ViewBuilder private var chatFailureBanner: some View {
        if case let .failed(message) = loader.chatTracker.phase {
            InlineBanner(
                text: message,
                icon: "exclamationmark.triangle.fill",
                tone: .danger,
                actionTitle: "Try again",
                action: { loader.retryChat() }
            )
            .padding(.horizontal, 12)
            .padding(.bottom, 6)
        }
    }

    @ViewBuilder private var chatPlaceholder: some View {
        if case let .failed(message) = loader.chatTracker.phase {
            ErrorStateView(
                title: "Chat did not open",
                message: message,
                retryTitle: "Try again",
                retry: { loader.retryChat() }
            )
            .background(Theme.groupedBackground)
        } else {
            LoadingStateView(title: loadMessage(.chat, loader.chatTracker.phase))
                .background(Theme.groupedBackground)
        }
    }

    // MARK: Terminal pane

    @ViewBuilder private var terminalContent: some View {
        if let terminal = loader.terminal {
            VStack(spacing: 0) {
                switch loader.terminalTracker.phase {
                case let .loading(stage):
                    InlineBanner(
                        text: loadMessage(.terminal, .loading(stage)),
                        icon: stage == .faceID ? "faceid" : "antenna.radiowaves.left.and.right",
                        tone: .info
                    )
                    .padding(.horizontal, 12)
                    .padding(.bottom, 6)
                case let .failed(message):
                    let busy = message == TermErrorText.text("busy")
                    InlineBanner(
                        text: message,
                        icon: "exclamationmark.triangle.fill",
                        tone: .danger,
                        actionTitle: busy && loader.fullControl ? "Take control" : "Try again",
                        action: {
                            if busy && loader.fullControl {
                                loader.retryTerminal(take: true)
                            } else {
                                loader.retryTerminal()
                            }
                        }
                    )
                    .padding(.horizontal, 12)
                    .padding(.bottom, 6)
                default:
                    EmptyView()
                }
                TerminalScreen(
                    model: terminal,
                    host: host,
                    session: opened.session,
                    canTakeControl: loader.fullControl,
                    takeControl: { loader.retryTerminal(take: true) },
                    reader: pane == .reader,
                    readerStyle: $readerStyle,
                    readerController: readerController
                )
                .id(terminal.id)
            }
        } else if case let .failed(message) = loader.terminalTracker.phase {
            let busy = message == TermErrorText.text("busy") && loader.fullControl
            ErrorStateView(
                title: "Terminal did not open",
                message: message,
                retryTitle: "Try again",
                retry: { loader.retryTerminal() },
                secondaryTitle: busy ? "Take control" : nil,
                secondary: busy ? { loader.retryTerminal(take: true) } : nil
            )
            .background(Theme.terminalBackground)
        } else {
            LoadingStateView(title: loadMessage(.terminal, loader.terminalTracker.phase))
                .background(Theme.terminalBackground)
        }
    }

    private func loadMessage(_ target: Pane, _ phase: PanePhase) -> String {
        let stage = phase.loadStage ?? .faceID
        switch (target, stage) {
        case (.chat, .faceID): return "Waiting for Face ID to open chat…"
        case (.chat, .connecting): return "Opening chat…"
        case (_, .faceID): return "Waiting for Face ID to open terminal…"
        case (_, .connecting): return "Connecting to terminal…"
        }
    }

    private func close() {
        loader.close()
        dismiss()
    }
}
