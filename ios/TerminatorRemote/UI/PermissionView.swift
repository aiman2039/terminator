import SwiftUI

/// One permission prompt: Deny or Allow once, each behind Face ID.
/// The computer sends one key (never Enter) and only while the prompt is
/// provably still the one shown here; else "This request is closed".
struct PermissionView: View {
    @EnvironmentObject private var client: HostClient
    @Environment(\.dismiss) private var dismiss
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    /// A local-only copy fixed when this screen opens. A newer list must
    /// close the screen, never replace the prompt the user saw.
    @State private var captured: Notice
    @State private var sending = false
    @State private var outcome: PermissionOutcome?

    init(notice: Notice) {
        _captured = State(initialValue: notice)
    }

    /// The live copy: a newer list can close the request while it shows.
    private var current: Notice? {
        client.notices.first { $0.id == captured.id }
    }

    private var closed: Bool {
        if outcome == .closed { return true }
        guard outcome == nil else { return false }
        return current.map { !client.canAnswer($0) || $0.permission != captured.permission } ?? true
    }

    private var isDone: Bool {
        if case .done = outcome { return true }
        return false
    }

    private var summary: String {
        captured.permission?.summary ?? ""
    }

    private var summaryText: String {
        summary.isEmpty ? AgentName.title(captured) : summary
    }

    private var truncated: Bool {
        captured.permission?.truncated ?? false
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Theme.Spacing.medium) {
                if closed {
                    InlineBanner(
                        text: PermissionOutcome.closedText,
                        icon: "lock.fill",
                        tone: .neutral
                    )
                } else if case let .failed(text) = outcome {
                    InlineBanner(
                        text: text,
                        icon: "exclamationmark.triangle.fill",
                        tone: .danger
                    )
                }

                Card {
                    VStack(alignment: .leading, spacing: 10) {
                        Label(AgentName.title(captured), systemImage: "hand.raised.fill")
                            .font(.headline)
                            .foregroundStyle(Theme.textPrimary)
                        if !summary.isEmpty {
                            Text(summary)
                                .font(.themeMono(.callout))
                                .foregroundStyle(Theme.textPrimary)
                                .textSelection(.enabled)
                                .padding(10)
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .background(Theme.codeBackground, in: RoundedRectangle(cornerRadius: Theme.Radius.small))
                        }
                        if truncated {
                            InlineBanner(
                                text: "This request is too long to show in full. Review it on the computer. Allow is off; Deny is still available.",
                                icon: "exclamationmark.triangle.fill",
                                tone: .warning
                            )
                        }
                    }
                }
                .contextMenu {
                    Button {
                        UIPasteboard.general.setItems(
                            [[UIPasteboard.typeAutomatic: summaryText]],
                            options: [UIPasteboard.OptionsKey.localOnly: true]
                        )
                        Announce.say("Request copied.")
                    } label: {
                        Label("Copy request", systemImage: "doc.on.doc")
                    }
                }

                Card {
                    VStack(alignment: .leading, spacing: 8) {
                        DetailRow(label: "Tool", value: toolName)
                        Divider().overlay(Theme.separator)
                        DetailRow(label: "Project", value: captured.project.isEmpty ? "—" : captured.project)
                        Divider().overlay(Theme.separator)
                        DetailRow(label: "Computer", value: client.name)
                        Divider().overlay(Theme.separator)
                        DetailRow(label: "Agent", value: AgentName.display(captured.agent))
                    }
                }

                Card(padding: 12) {
                    HStack(alignment: .top, spacing: 10) {
                        Image(systemName: "faceid")
                            .foregroundStyle(Theme.info)
                            .accessibilityHidden(true)
                        VStack(alignment: .leading, spacing: 3) {
                            Text("Face ID for each answer")
                                .font(.subheadline.weight(.semibold))
                                .foregroundStyle(Theme.textPrimary)
                            Text("Allow once presses the agent's allow-once key. Deny presses Esc. Enter is never pressed, and this phone never sends an always-allow key.")
                                .font(.footnote)
                                .foregroundStyle(Theme.textSecondary)
                        }
                    }
                }
                .accessibilityElement(children: .combine)
            }
            .padding(Theme.Spacing.large)
        }
        .background(Theme.groupedBackground)
        .navigationTitle("Permission")
        .navigationBarTitleDisplayMode(.inline)
        .safeAreaInset(edge: .bottom) { buttons }
        .overlay(alignment: .top) { toast }
        .animation(Theme.animation(reduceMotion), value: outcome)
        .onAppear {
            if closed { Announce.say(PermissionOutcome.closedText) }
        }
    }

    private var toolName: String {
        let tool = captured.permission?.tool ?? ""
        return tool.isEmpty ? "—" : tool
    }

    private var buttons: some View {
        VStack(spacing: 8) {
            if sending {
                Text("Sending answer…")
                    .font(.caption)
                    .foregroundStyle(Theme.textSecondary)
            }
            HStack(spacing: 12) {
                Button {
                    send(.deny)
                } label: {
                    Label("Deny", systemImage: "xmark")
                        .frame(maxWidth: .infinity)
                }
                .buttonStyle(DestructiveButtonStyle(fullWidth: true))
                .accessibilityHint("Presses Esc on the computer. Face ID is required.")
                Button {
                    send(.allowOnce)
                } label: {
                    Label("Allow once", systemImage: "checkmark")
                        .frame(maxWidth: .infinity)
                }
                .buttonStyle(PrimaryButtonStyle(fullWidth: true))
                .disabled(truncated)
                .accessibilityHint("Presses the allow-once key on the computer. Face ID is required.")
            }
            .disabled(sending || closed || isDone)
        }
        .padding(.horizontal, Theme.Spacing.medium)
        .padding(.vertical, Theme.Spacing.small)
        .background(.bar)
        .accessibilityElement(children: .contain)
    }

    @ViewBuilder private var toast: some View {
        if case let .done(text) = outcome {
            Label(text, systemImage: "checkmark.circle.fill")
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(Theme.textPrimary)
                .padding(.horizontal, 16)
                .padding(.vertical, 10)
                .background(.thinMaterial, in: Capsule())
                .padding(.top, 8)
                .transition(.move(edge: .top).combined(with: .opacity))
        }
    }

    private func send(_ choice: PermissionChoice) {
        guard !sending else { return }
        let target = captured
        guard current.map({ client.canAnswer($0) && $0.permission == target.permission }) ?? false else {
            outcome = .closed
            Announce.say(PermissionOutcome.closedText)
            return
        }
        if choice == .allowOnce && truncated {
            outcome = .failed(RemoteErrorText.text("truncated"))
            return
        }
        sending = true
        Task {
            do {
                try await client.answer(target, choice)
                outcome = .done(choice.doneText)
                Announce.say(choice.doneText)
                try? await Task.sleep(for: .seconds(1.2))
                sending = false
                dismiss()
            } catch {
                outcome = PermissionOutcome.from(error: error)
                switch outcome {
                case let .failed(text):
                    Announce.say(text)
                case .closed:
                    Announce.say(PermissionOutcome.closedText)
                default:
                    break
                }
                sending = false
            }
        }
    }
}
