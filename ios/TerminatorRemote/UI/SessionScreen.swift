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
        // Reuse a load that is already in flight. Only an explicit Try again or
        // Take control (force) starts another Face ID prompt.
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
        let openChat = chat
        let openTerminal = terminal
        chat = nil
        terminal = nil
        openChat?.close()
        openTerminal?.close()
    }
}

/// One session full screen: its terminal, or its agent chat. Each open asks
/// for Face ID (a fresh signature bound to this connection).
struct SessionScreen: View {
    enum Pane: String, CaseIterable, Identifiable {
        case chat = "Chat"
        case terminal = "Terminal"
        var id: String { rawValue }
    }

    @ObservedObject var host: HostClient
    let opened: OpenedScreen
    @Environment(\.dismiss) private var dismiss
    @Environment(\.colorScheme) private var systemScheme
    @StateObject private var loader: SessionLoader
    @State private var pane: Pane
    @State private var reader = false

    init(host: HostClient, opened: OpenedScreen) {
        self.host = host
        self.opened = opened
        _loader = StateObject(wrappedValue: SessionLoader(host: host, opened: opened))
        _pane = State(initialValue: opened.session.chat ? .chat : .terminal)
    }

    private var terminalPane: Bool { pane == .terminal }
    /// Reader uses the app's adaptive theme; the raw terminal stays dark.
    private var terminalReader: Bool { terminalPane && reader }
    private var darkChrome: Bool { terminalPane && !terminalReader }

    var body: some View {
        NavigationStack {
            VStack(spacing: 0) {
                if opened.session.chat {
                    Picker("View", selection: $pane) {
                        ForEach(Pane.allCases) { Text($0.rawValue).tag($0) }
                    }
                    .pickerStyle(.segmented)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 6)
                    .background(paneBackground)
                    .colorScheme(darkChrome ? .dark : systemScheme)
                }
                if host.status != .online && host.status != .idle {
                    ConnectionBanner(status: host.status, name: host.name, reconnect: { host.connect() })
                        .padding(.horizontal, 12)
                        .padding(.vertical, 6)
                        .background(paneBackground)
                        .colorScheme(darkChrome ? .dark : systemScheme)
                }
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
                ToolbarItem(placement: .principal) {
                    VStack(spacing: 1) {
                        Text(opened.session.label)
                            .font(.headline)
                            .lineLimit(1)
                        if !opened.session.project.isEmpty {
                            Text(opened.session.project)
                                .font(.caption2)
                                .foregroundStyle(.secondary)
                                .lineLimit(1)
                        }
                    }
                }
                ToolbarItemGroup(placement: .topBarTrailing) {
                    StatusBadge(
                        text: loader.fullControl ? "Full control" : "View only",
                        icon: loader.fullControl ? "lock.open.fill" : "eye",
                        tone: loader.fullControl ? .success : .neutral
                    )
                }
            }
            .toolbarBackground(paneBackground, for: .navigationBar)
            .toolbarColorScheme(darkChrome ? .dark : systemScheme, for: .navigationBar)
            .toolbarBackground(.visible, for: .navigationBar)
        }
        .task(id: pane) {
            switch pane {
            case .chat: loader.ensureChat()
            case .terminal: loader.ensureTerminal()
            }
        }
        .onDisappear { loader.close() }
    }

    private var paneBackground: Color {
        darkChrome ? Theme.terminalBackground : Theme.groupedBackground
    }

    @ViewBuilder private var content: some View {
        switch pane {
        case .chat: chatContent
        case .terminal: terminalContent.colorScheme(terminalReader ? systemScheme : .dark)
        }
    }

    // MARK: Chat pane

    @ViewBuilder private var chatContent: some View {
        if let chat = loader.chat {
            VStack(spacing: 0) {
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
                ChatView(model: chat, host: host, canSend: loader.fullControl)
            }
        } else if case let .failed(message) = loader.chatTracker.phase {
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
                    chat: loader.chat,
                    reader: $reader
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
        case (.terminal, .faceID): return "Waiting for Face ID to open terminal…"
        case (.terminal, .connecting): return "Connecting to terminal…"
        }
    }

    private func close() {
        loader.close()
        dismiss()
    }
}
