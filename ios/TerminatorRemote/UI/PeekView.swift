import SwiftUI

/// Read-only screen snapshot of the notice's terminal. Nothing is sent to the terminal.
struct PeekView: View {
    @EnvironmentObject private var client: HostClient
    @Environment(\.dismiss) private var dismiss
    let notice: Notice
    @State private var screen: String?
    @State private var error: String?
    @State private var loading = false
    @State private var replying = false
    @State private var acting = false
    @State private var confirmDismiss = false
    /// The computer keeps screens off while its notice-text switch is off.
    @State private var screenTextOff = false
    /// The Snooze or Dismiss that failed, so Try again repeats it.
    @State private var failedAction: (() async throws -> Void)?

    var body: some View {
        VStack(spacing: 0) {
            summary
            // Show an error before any stale screen content.
            if let error {
                InlineBanner(
                    text: error,
                    icon: "exclamationmark.triangle.fill",
                    tone: .danger,
                    actionTitle: "Try again",
                    action: retry,
                    dismiss: {
                        self.error = nil
                        failedAction = nil
                    }
                )
                .padding(.horizontal, Theme.Spacing.medium)
                .padding(.top, Theme.Spacing.small)
            }
            content
        }
        .background(Theme.groupedBackground)
        .navigationTitle("Peek")
        .navigationBarTitleDisplayMode(.inline)
        .task { await load() }
        .refreshable { await load() }
        .safeAreaInset(edge: .bottom) { bottomBar }
        .confirmationDialog("Dismiss this notice?", isPresented: $confirmDismiss, titleVisibility: .visible) {
            Button("Dismiss", role: .destructive) {
                act { try await client.dismiss(notice) }
            }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("It leaves the list on this iPhone and the computer.")
        }
        .sheet(isPresented: $replying) {
            ReplySheet(notice: notice, onSent: { dismiss() })
                .environmentObject(client)
        }
    }

    private var summary: some View {
        VStack(alignment: .leading, spacing: 4) {
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 8) {
                    agentName
                    stateBadge
                    Spacer(minLength: 4)
                    createdText
                }
                VStack(alignment: .leading, spacing: 4) {
                    HStack(spacing: 8) {
                        agentName
                        Spacer(minLength: 4)
                        createdText
                    }
                    stateBadge
                }
            }
            Text(notice.project.isEmpty ? "No project" : notice.project)
                .font(.subheadline)
                .foregroundStyle(Theme.textSecondary)
                .lineLimit(2)
        }
        .padding(.horizontal, Theme.Spacing.large)
        .padding(.vertical, Theme.Spacing.small)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Theme.surface)
        .overlay(alignment: .bottom) { Divider().overlay(Theme.separator) }
        .accessibilityElement(children: .combine)
    }

    private var agentName: some View {
        Text(AgentName.display(notice.agent))
            .font(.headline)
            .foregroundStyle(Theme.textPrimary)
            .fixedSize(horizontal: false, vertical: true)
    }

    private var stateBadge: some View {
        StatusBadge(
            text: NoticeStateText.text(notice.state),
            icon: NoticeStateText.icon(notice.state),
            tone: notice.state.contains("waiting") ? .warning : .neutral
        )
    }

    @ViewBuilder private var createdText: some View {
        if let created = notice.created {
            Text(created, style: .relative)
                .font(.caption)
                .foregroundStyle(Theme.textSecondary)
        }
    }

    @ViewBuilder private var content: some View {
        if let screen {
            VStack(spacing: 0) {
                if loading {
                    HStack(spacing: 8) {
                        ProgressView()
                        Text("Refreshing screen…")
                            .font(.caption)
                            .foregroundStyle(Theme.textSecondary)
                    }
                    .padding(.vertical, 6)
                }
                ScrollView([.vertical, .horizontal]) {
                    Text(screen)
                        .font(.themeMono(.footnote))
                        .foregroundStyle(Theme.textPrimary)
                        .textSelection(.enabled)
                        .fixedSize()
                        .padding()
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(Theme.codeBackground)
                }
                if error != nil {
                    Text("Showing the last screen. The refresh failed.")
                        .font(.caption)
                        .foregroundStyle(Theme.textSecondary)
                        .padding(.vertical, 6)
                }
            }
        } else if loading {
            LoadingStateView(title: "Loading screen…")
        } else if screenTextOff {
            EmptyStateView(
                icon: "text.badge.xmark",
                title: "Screen text is off",
                message: "To see the screen here, open Settings → Notifications → iPhone app on the computer. At “Notice text on the iPhone”, turn on “Show the notice text”.",
                actionTitle: "Try again",
                action: { Task { await load() } }
            )
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        } else {
            EmptyStateView(
                icon: "rectangle.dashed",
                title: "No screen available",
                message: "This notice has no screen snapshot yet. Try again.",
                actionTitle: "Try again",
                action: { Task { await load() } }
            )
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }

    private var bottomBar: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 10) {
                mainButtons
                moreMenu
            }
            VStack(spacing: 8) {
                mainButtons
                moreMenu.frame(maxWidth: .infinity)
            }
        }
        .frame(maxWidth: .infinity)
        .padding(.horizontal, Theme.Spacing.medium)
        .padding(.vertical, Theme.Spacing.small)
        .background(.bar)
    }

    /// Open chat is the main action when this iPhone may open the session;
    /// Reply shows only while the agent waits for input.
    @ViewBuilder private var mainButtons: some View {
        let canReply = NoticeRules.canReply(live)
        if let session = client.openableSession(live) {
            OpenChatButton(host: client, session: session)
                .buttonStyle(PrimaryButtonStyle(fullWidth: true))
                .disabled(acting)
            if canReply {
                replyButton.buttonStyle(SecondaryButtonStyle())
            }
        } else if canReply {
            replyButton.buttonStyle(PrimaryButtonStyle(fullWidth: true))
        }
    }

    /// The newest copy: the agent can stop waiting while this screen shows.
    private var live: Notice {
        client.notices.first { $0.id == notice.id } ?? notice
    }

    private var replyButton: some View {
        Button {
            replying = true
        } label: {
            Label("Reply", systemImage: "arrowshape.turn.up.left.fill")
                .fixedSize(horizontal: false, vertical: true)
        }
        .disabled(acting)
        .accessibilityHint("Opens the one-line reply sheet. Text is typed without Enter.")
    }

    private var moreMenu: some View {
        Menu {
            Button {
                act { try await client.snooze(notice, minutes: 15) }
            } label: {
                Label("Snooze 15 min", systemImage: "clock")
            }
            Button {
                act { try await client.snooze(notice, minutes: 60) }
            } label: {
                Label("Snooze 1 hour", systemImage: "clock.badge")
            }
            Divider()
            Button(role: .destructive) {
                confirmDismiss = true
            } label: {
                Label("Dismiss…", systemImage: "trash")
            }
        } label: {
            Label("More", systemImage: "ellipsis.circle")
                .font(.headline)
                .foregroundStyle(Theme.accent)
                .fixedSize(horizontal: false, vertical: true)
                .padding(.horizontal, 14)
                .frame(minHeight: Theme.tapTarget)
                .background(
                    Theme.surface,
                    in: RoundedRectangle(cornerRadius: Theme.Radius.button, style: .continuous)
                )
                .overlay(
                    RoundedRectangle(cornerRadius: Theme.Radius.button, style: .continuous)
                        .strokeBorder(Theme.separator, lineWidth: 1)
                )
        }
        .disabled(acting)
        .accessibilityLabel("More actions")
        .accessibilityHint("Snooze or dismiss this notice.")
    }

    private func load() async {
        if loading { return }
        loading = true
        defer { loading = false }
        do {
            screen = try await client.peek(notice)
            screenTextOff = false
            error = nil
            failedAction = nil
        } catch where NoticeRules.isScreenTextOff(error) {
            // The user turned it off: also drop a screen loaded before.
            screen = nil
            screenTextOff = true
            self.error = nil
            failedAction = nil
            Announce.say("Screen text is off on the computer.")
        } catch {
            failedAction = nil
            self.error = RemoteError.describe(error)
            Announce.say(self.error ?? "")
        }
    }

    private func retry() {
        if let failedAction {
            act(failedAction)
        } else {
            Task { await load() }
        }
    }

    private func act(_ work: @escaping () async throws -> Void) {
        guard !acting else { return }
        acting = true
        Task {
            do {
                try await work()
                failedAction = nil
                acting = false
                dismiss()
            } catch {
                failedAction = work
                self.error = RemoteError.describe(error)
                Announce.say(self.error ?? "")
                acting = false
            }
        }
    }
}
