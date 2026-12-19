import SwiftUI
import UIKit

/// One session full screen: its terminal, or its agent chat. Each open asks
/// for Face ID (a fresh signature bound to this connection).
struct SessionScreen: View {
    enum Pane: String, CaseIterable, Identifiable {
        case chat = "Chat"
        case terminal = "Terminal"
        var id: String { rawValue }
    }

    private static let terminalBackground = Color(red: 0.043, green: 0.063, blue: 0.09)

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

    private var terminalPane: Bool { pane == .terminal }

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
                    .background(terminalPane ? Self.terminalBackground : Color(uiColor: .systemGroupedBackground))
                    .colorScheme(terminalPane ? .dark : .light)
                }
                content
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
            .background(terminalPane ? Self.terminalBackground : Color(uiColor: .systemGroupedBackground))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarLeading) {
                    Button { close() } label: {
                        Image(systemName: "xmark")
                            .font(.system(size: 15, weight: .semibold))
                    }
                    .accessibilityLabel("Close")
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
                ToolbarItem(placement: .topBarTrailing) {
                    StatusPill(
                        text: fullControl ? "Full control" : "View only",
                        color: fullControl ? .green : .gray
                    )
                }
            }
            .toolbarBackground(
                terminalPane ? Self.terminalBackground : Color(uiColor: .systemBackground),
                for: .navigationBar
            )
            .toolbarColorScheme(terminalPane ? .dark : .light, for: .navigationBar)
            .toolbarBackground(.visible, for: .navigationBar)
        }
        .task(id: pane) { await ensureOpen(take: false) }
    }

    @ViewBuilder private var content: some View {
        if let error {
            VStack(spacing: 12) {
                Image(systemName: "exclamationmark.triangle")
                    .font(.title2)
                    .foregroundStyle(.orange)
                Text(error).multilineTextAlignment(.center)
                if error == TermErrorText.text("busy") && fullControl {
                    Button("Take control") { Task { await ensureOpen(take: true) } }
                        .buttonStyle(.borderedProminent)
                }
                Button("Try again") { Task { await ensureOpen(take: false) } }
                    .buttonStyle(.bordered)
            }
            .padding()
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(Color(uiColor: .systemGroupedBackground))
        } else if pane == .chat, let chat {
            ChatView(model: chat, host: host, canSend: canControl)
        } else if pane == .terminal, let terminal {
            TerminalScreen(
                model: terminal,
                host: host,
                canTakeControl: fullControl,
                takeControl: { Task { await reopenControl() } }
            )
            .id(terminal.id)
        } else {
            ProgressView("Waiting for Face ID…")
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .background(Color(uiColor: .systemGroupedBackground))
        }
    }

    /// The computer allows this iPhone to control (scope is Full control).
    private var canControl: Bool {
        opened.control && host.hostsInfo?.canControl == true
    }

    /// This session can send input: control allowed and not a view-only editor.
    private var fullControl: Bool {
        canControl && !opened.session.viewOnly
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
                let previous = terminal
                let openedTerminal = try await host.openTerminal(opened.session, control: canControl, take: take)
                terminal = openedTerminal
                previous?.close()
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
