import SwiftUI

/// One permission prompt: Deny or Allow once, each behind Face ID.
/// The computer sends one key (never Enter) and only while the prompt is
/// provably still the one shown here; else "This request is closed".
/// With `permission-details-v1` the screen shows the full request, and Allow
/// once signs exactly that text after its end was on the screen.
struct PermissionView: View {
    @EnvironmentObject private var client: HostClient
    @Environment(\.dismiss) private var dismiss
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.scenePhase) private var scenePhase
    /// A local-only copy fixed when this screen opens. A newer list must
    /// close the screen, never replace the prompt the user saw.
    @State private var captured: Notice
    @State private var sending = false
    @State private var outcome: PermissionOutcome?
    /// The full request, only while this screen shows.
    @StateObject private var review = PermissionReview()

    /// False inside the session itself, which already shows its chat.
    private let offersChat: Bool

    init(notice: Notice, offersChat: Bool = true) {
        _captured = State(initialValue: notice)
        self.offersChat = offersChat
    }

    /// The live copy: a newer list can close the request while it shows.
    private var current: Notice? {
        client.notices.first { $0.id == captured.id }
    }

    private var closed: Bool {
        if outcome == .closed { return true }
        guard !isDone else { return false }
        return current.map { !isOpen($0) } ?? true
    }

    /// The live notice still has the prompt of this screen.
    private func isOpen(_ live: Notice) -> Bool {
        client.canAnswer(live) && captured.permission?.isSame(as: live.permission) == true
    }

    /// Loads the full request again when one of these changes.
    private struct LoadKey: Equatable {
        let offered: Bool
        let ready: Bool
        let waiting: Bool
    }

    private var loadKey: LoadKey {
        LoadKey(
            offered: !closed && !isDone && (current.map { client.offersDetails($0) } ?? false),
            ready: client.status == .online && scenePhase != .background,
            waiting: review.phase == .waiting
        )
    }

    private var canAllow: Bool { review.canAllow(captured.permission) }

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
        // Its height is the part of the scroll view above the buttons.
        GeometryReader { area in
            scroll(viewport: area.size.height)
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
        .onDisappear { review.clear() }
        .onChange(of: scenePhase) { _, phase in
            // The app lock starts here too.
            if phase == .background { review.clear() }
        }
        .onChange(of: closed) { _, closed in
            if closed { review.clear() }
        }
        .onChange(of: review.reachedEnd) { _, reached in
            if reached { Announce.say("End of the request. Allow once is available.") }
        }
        .task(id: loadKey) { await loadDetails(loadKey) }
    }

    private func loadDetails(_ key: LoadKey) async {
        review.offer(key.offered)
        guard key.offered, key.ready, review.phase == .waiting, let prompt = captured.permission else { return }
        let gone = await review.load(eventSeq: prompt.eventSeq) {
            try await client.permissionDetails(captured)
        }
        if gone {
            outcome = .closed
            Announce.say(PermissionOutcome.closedText)
            await client.refresh()
        } else if case let .blocked(text) = review.phase {
            Announce.say(text)
            await client.refresh()
        }
    }

    private func scroll(viewport: CGFloat) -> some View {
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
                        if let details = review.details {
                            let generation = review.generation
                            PermissionDetailsView(details: details, viewport: viewport) {
                                review.endShown(generation)
                            }
                            .id(generation)
                        } else if !summary.isEmpty {
                            Text(summary)
                                .font(.themeMono(.callout))
                                .foregroundStyle(Theme.textPrimary)
                                .textSelection(.enabled)
                                .padding(10)
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .background(Theme.codeBackground, in: RoundedRectangle(cornerRadius: Theme.Radius.small))
                        }
                        if !closed { detailsState }
                    }
                }
                .contextMenu {
                    // Never the full request.
                    if review.details == nil {
                        Button {
                            LocalPasteboard.string = summaryText
                            Announce.say("Request copied.")
                        } label: {
                            Label("Copy request", systemImage: "doc.on.doc")
                        }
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

                if offersChat, let session = client.openableSession(captured) {
                    OpenChatButton(host: client, session: session)
                        .buttonStyle(SecondaryButtonStyle(fullWidth: true))
                        .disabled(sending)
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
        .coordinateSpace(name: PermissionDetailsView.space)
    }

    /// Why Allow once is off, when the text itself does not say it.
    @ViewBuilder private var detailsState: some View {
        switch review.phase {
        case .summary:
            if truncated {
                InlineBanner(
                    text: PermissionPrompt.hiddenDetailsText,
                    icon: "exclamationmark.triangle.fill",
                    tone: .warning
                )
            }
        case .waiting, .loading:
            HStack(spacing: 8) {
                ProgressView()
                Text(client.status == .online ? "Loading the full request…" : "Waiting for the computer…")
                    .font(.footnote)
                    .foregroundStyle(Theme.textSecondary)
            }
            .accessibilityElement(children: .combine)
        case .shown:
            EmptyView()
        case let .blocked(text):
            InlineBanner(
                text: text,
                icon: "exclamationmark.triangle.fill",
                tone: .warning,
                actionTitle: "Load again",
                action: { review.retry() }
            )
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
            } else if review.phase == .shown, !review.reachedEnd, !closed {
                Text("Scroll to the end to allow this request.")
                    .font(.caption)
                    .foregroundStyle(Theme.textSecondary)
                    .fixedSize(horizontal: false, vertical: true)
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
                .disabled(!canAllow)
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
        guard current.map(isOpen) ?? false else {
            outcome = .closed
            Announce.say(PermissionOutcome.closedText)
            return
        }
        if choice == .allowOnce && !canAllow {
            outcome = .failed(RemoteErrorText.text("truncated"))
            return
        }
        // The very value on the screen; nil under the summary rule.
        let shown = review.details
        let generation = review.generation
        sending = true
        Task {
            do {
                try await client.answer(
                    target, choice, shown: shown,
                    stillShown: { review.generation == generation }
                )
                outcome = .done(choice.doneText)
                Announce.say(choice.doneText)
                try? await Task.sleep(for: .seconds(1.2))
                sending = false
                dismiss()
            } catch {
                outcome = PermissionOutcome.from(error: error)
                if let error = error as? RPCError, error.endsReview { review.failed(error) }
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
