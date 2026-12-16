import SwiftUI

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
    @State private var pane: Pane
    @State private var terminal: TerminalModel?
    @State private var chat: ChatModel?
    @State private var error: String?
    @State private var busy = false

    init(host: HostClient, opened: OpenedScreen) {
        self.host = host
        self.opened = opened
        _pane = State(initialValue: opened.session.chat ? .chat : .terminal)
    }

    var body: some View {
        NavigationStack {
            content
                .navigationTitle(opened.session.label)
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) {
                        Button("Done") { close() }
                    }
                    if opened.session.chat {
                        ToolbarItem(placement: .principal) {
                            Picker("View", selection: $pane) {
                                ForEach(Pane.allCases) { Text($0.rawValue).tag($0) }
                            }
                            .pickerStyle(.segmented)
                        }
                    }
                }
        }
        .task(id: pane) { await ensureOpen(take: false) }
    }

    @ViewBuilder private var content: some View {
        if let error {
            VStack(spacing: 12) {
                Text(error).multilineTextAlignment(.center)
                if error == TermErrorText.text("busy") {
                    Button("Take control") { Task { await ensureOpen(take: true) } }
                        .buttonStyle(.borderedProminent)
                }
                Button("Try again") { Task { await ensureOpen(take: false) } }
            }
            .padding()
        } else if pane == .chat, let chat {
            ChatView(model: chat, host: host, canSend: canControl)
        } else if pane == .terminal, let terminal {
            TerminalScreen(model: terminal, takeControl: { Task { await reopenControl() } })
        } else {
            ProgressView("Waiting for Face ID…")
        }
    }

    private var canControl: Bool {
        opened.control && host.hostsInfo?.canControl == true
    }

    private func ensureOpen(take: Bool) async {
        guard !busy else { return }
        busy = true
        defer { busy = false }
        do {
            switch pane {
            case .chat where chat == nil:
                chat = try await host.openChat(opened.session)
            case .terminal where terminal == nil || take:
                terminal?.close()
                terminal = try await host.openTerminal(opened.session, control: canControl, take: take)
            default:
                break
            }
            error = nil
        } catch {
            self.error = RemoteError.describe(error)
        }
    }

    /// Take control: an explicit tap; the other iPhone gets view only.
    private func reopenControl() async {
        await ensureOpen(take: true)
    }

    private func close() {
        terminal?.close()
        chat?.close()
        dismiss()
    }
}
