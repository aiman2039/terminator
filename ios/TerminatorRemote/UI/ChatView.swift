import SwiftUI
import UIKit

/// The agent chat of one session, from the agent's own conversation file.
/// Read only in View; Full control adds the composer. Send types without
/// Enter; only Send and submit presses Enter, bound to the state shown.
struct ChatView: View {
    @ObservedObject var model: ChatModel
    @ObservedObject var host: HostClient
    let canSend: Bool
    @EnvironmentObject private var links: LinkCoordinator
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.scenePhase) private var scenePhase
    @State private var showThinking = false
    @State private var selectText = false
    @State private var draft = ""
    @State private var error: String?
    @State private var sending = false
    @State private var follow = ChatFollowState()
    @State private var diffFiles: [DiffFile] = []
    @State private var showReview = false
    @StateObject private var dictation = DictationController()
    @State private var dictationBase = ""
    @FocusState private var composerFocused: Bool

    private var visibleTurns: [ChatTurn] {
        model.store.visible(showThinking: showThinking)
    }

    var body: some View {
        VStack(spacing: 0) {
            PermissionBanner(host: host, sessionId: model.session.id)
            chatScroll
            if canSend {
                composer
                    .onChange(of: model.store.ended) { _, _ in
                        if model.store.ended != nil {
                            composerFocused = false
                            dictation.stop()
                        }
                    }
            } else {
                InlineBanner(
                    text: "View only. Full control lets you type messages.",
                    icon: "eye",
                    tone: .neutral
                )
                .padding(.horizontal, 12)
                .padding(.vertical, 8)
                .background(.bar)
            }
        }
        .background(Theme.groupedBackground)
        .environment(\.openURL, links.openURLAction(project: model.session.project, room: host.id))
        .onAppear { takePendingDraft() }
        .onDisappear { dictation.stop() }
        .onChange(of: scenePhase) { _, phase in
            if phase != .active { dictation.stop() }
        }
        .onChange(of: host.pendingComposerDraft) { _, _ in takePendingDraft() }
        .onChange(of: dictation.transcript) { _, text in
            guard dictation.listening || !text.isEmpty else { return }
            draft = DictationText.merge(base: dictationBase, transcript: text)
        }
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                overflowMenu
            }
        }
        .sheet(isPresented: $showReview) {
            ReviewSheet(files: diffFiles, title: "Review")
        }
        .onChange(of: model.store.revision, initial: true) { _, _ in
            diffFiles = model.store.diffTurns.flatMap { turn in
                DiffParser.parse(turn.unified ?? "", fallbackPath: turn.path ?? "Diff")
            }
        }
        .onChange(of: showThinking) { _, on in
            Announce.say(on ? "Thinking shown." : "Thinking hidden.")
        }
        .onChange(of: selectText) { _, on in
            Announce.say(on ? "Select text on." : "Select text off.")
        }
    }

    // MARK: Scroll

    private var chatScroll: some View {
        GeometryReader { outer in
            ScrollViewReader { proxy in
                ZStack(alignment: .bottom) {
                    ScrollView {
                        LazyVStack(alignment: .leading, spacing: 10) {
                            if visibleTurns.isEmpty {
                                if !model.store.hasLoaded {
                                    HStack(spacing: 10) {
                                        ProgressView()
                                        Text("Loading chat…")
                                            .font(.subheadline)
                                            .foregroundStyle(Theme.textSecondary)
                                    }
                                    .padding(.vertical, 24)
                                    .frame(maxWidth: .infinity)
                                } else {
                                    EmptyStateView(
                                        icon: "text.bubble",
                                        title: "No messages yet",
                                        message: showThinking ? "This chat has no turns." : "This chat has no messages."
                                    )
                                }
                            } else {
                                ForEach(visibleTurns) { turn in
                                    TurnView(
                                        turn: turn,
                                        selectText: selectText,
                                        project: model.session.project,
                                        room: host.id
                                    )
                                    .equatable()
                                    .id(turn.index)
                                }
                            }
                            if let ended = model.store.ended {
                                InlineBanner(
                                    text: TermErrorText.ended(ended),
                                    icon: "flag.checkered",
                                    tone: .neutral
                                )
                            }
                            if !visibleTurns.isEmpty {
                                Color.clear
                                    .frame(height: 1)
                                    .id("chat-bottom")
                            }
                        }
                        .padding(Theme.Spacing.medium)
                        .background(
                            GeometryReader { geo in
                                let frame = geo.frame(in: .named("chat-scroll"))
                                Color.clear.preference(
                                    key: ChatScrollMetricsKey.self,
                                    value: ChatScrollMetrics(
                                        bottom: frame.maxY,
                                        contentHeight: frame.maxY - frame.minY,
                                        offset: -frame.minY
                                    )
                                )
                            }
                        )
                    }
                    .coordinateSpace(name: "chat-scroll")
                    .onPreferenceChange(ChatScrollMetricsKey.self) { metrics in
                        follow.geometryChanged(
                            bottom: metrics.bottom,
                            viewportHeight: outer.size.height,
                            contentHeight: metrics.contentHeight,
                            offset: metrics.offset
                        )
                    }
                    .onAppear {
                        if follow.appeared(turns: visibleTurns) {
                            scrollToBottom(proxy: proxy)
                        }
                    }
                    .onChange(of: model.store.revision) { _, _ in
                        let oldUnread = follow.unread
                        if follow.update(turns: visibleTurns, countUnread: true) {
                            scrollToBottom(proxy: proxy)
                        }
                        if oldUnread == 0, follow.unread > 0 {
                            Announce.say("New message.")
                        }
                    }
                    .onChange(of: showThinking) { _, _ in
                        if follow.update(turns: visibleTurns, countUnread: false) {
                            scrollToBottom(proxy: proxy)
                        }
                    }
                    if follow.unread > 0 {
                        Button {
                            follow.jumpedToBottom()
                            scrollToBottom(proxy: proxy)
                            Announce.say("At newest message.")
                        } label: {
                            Label(
                                follow.unread == 1 ? "1 new message" : "\(follow.unread) new messages",
                                systemImage: "arrow.down.circle.fill"
                            )
                            .font(.subheadline.weight(.semibold))
                            .foregroundStyle(Color.white)
                            .padding(.horizontal, 14)
                            .padding(.vertical, 10)
                            .frame(minHeight: Theme.tapTarget)
                            .background(Theme.accent, in: Capsule())
                            .shadow(radius: 4, y: 2)
                        }
                        .buttonStyle(PressableButtonStyle())
                        .padding(.bottom, 10)
                        .accessibilityHint("Scrolls to the newest message.")
                    }
                }
            }
        }
    }

    private func scrollToBottom(proxy: ScrollViewProxy) {
        let reduce = reduceMotion
        // Wait for the new turn to lay out, then follow it.
        DispatchQueue.main.async {
            if reduce {
                proxy.scrollTo("chat-bottom", anchor: .bottom)
            } else {
                withAnimation(.default) {
                    proxy.scrollTo("chat-bottom", anchor: .bottom)
                }
            }
        }
    }

    // MARK: Composer

    private var composer: some View {
        VStack(alignment: .leading, spacing: 8) {
            if let error {
                InlineBanner(
                    text: error,
                    icon: "exclamationmark.triangle.fill",
                    tone: .danger,
                    dismiss: { self.error = nil }
                )
            }
            if let dictationError = dictation.error {
                InlineBanner(
                    text: dictationError,
                    icon: "mic.slash.fill",
                    tone: .warning,
                    dismiss: { dictation.error = nil }
                )
            }
            HStack(alignment: .bottom, spacing: 8) {
                TextField("Message", text: $draft, axis: .vertical)
                    .lineLimit(1...6)
                    .font(.body)
                    .textFieldStyle(.roundedBorder)
                    .focused($composerFocused)
                    .accessibilityLabel("Message")
                    .accessibilityHint("Grows as you type. Type does not press Enter.")
                Button {
                    if dictation.listening {
                        dictation.stop()
                    } else {
                        dictationBase = draft
                        Task { await dictation.start() }
                    }
                } label: {
                    Image(systemName: dictation.listening ? "stop.circle.fill" : "mic.fill")
                        .font(.title3)
                        .foregroundStyle(dictation.listening ? Theme.danger : Theme.accent)
                        .frame(width: Theme.tapTarget, height: Theme.tapTarget)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(dictation.listening ? "Stop dictation" : "Dictate")
                .accessibilityHint("Dictates into the message draft. It never sends the message.")
            }
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 10) {
                    typeButton(fullWidth: false)
                    Spacer(minLength: 4)
                    sendButton(fullWidth: false)
                }
                VStack(spacing: 8) {
                    sendButton(fullWidth: true)
                    typeButton(fullWidth: true)
                }
            }
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 8) {
                    if sending { ProgressView().controlSize(.small) }
                    Text("Agent: \(stateText)")
                        .font(.caption)
                        .foregroundStyle(Theme.textSecondary)
                    Spacer(minLength: 4)
                    enterState
                }
                VStack(alignment: .leading, spacing: 4) {
                    if sending { ProgressView().controlSize(.small) }
                    Text("Agent: \(stateText)")
                        .font(.caption)
                        .foregroundStyle(Theme.textSecondary)
                    enterState
                }
            }
            Text(enterRuleText)
                .font(.caption)
                .foregroundStyle(Theme.textSecondary)
                .fixedSize(horizontal: false, vertical: true)
        }
        .padding(Theme.Spacing.medium)
        .background(.bar)
    }

    private func typeButton(fullWidth: Bool) -> some View {
        Button {
            send(submit: false)
        } label: {
            Label("Type", systemImage: "text.cursor")
                .multilineTextAlignment(.center)
                .fixedSize(horizontal: false, vertical: true)
        }
        .buttonStyle(SecondaryButtonStyle(fullWidth: fullWidth))
        .disabled(sending || ChatText.clean(draft) == nil)
        .accessibilityHint("Types the message into the agent terminal without pressing Enter.")
    }

    private func sendButton(fullWidth: Bool) -> some View {
        Button {
            send(submit: true)
        } label: {
            Label("Type and press Enter", systemImage: "return")
                .multilineTextAlignment(.center)
                .fixedSize(horizontal: false, vertical: true)
        }
        .buttonStyle(PrimaryButtonStyle(fullWidth: fullWidth))
        .disabled(sending || ChatText.clean(draft) == nil || !model.store.canSubmit)
        .accessibilityHint(model.store.canSubmit
            ? "Types the message and presses Enter."
            : "Not available now. Enter works only while the agent waits for input or is done.")
    }

    private var enterState: some View {
        Text(model.store.canSubmit ? "Enter on" : "Enter off")
            .font(.caption.weight(.semibold))
            .foregroundStyle(model.store.canSubmit ? Theme.success : Theme.textSecondary)
    }

    private var stateText: String {
        NoticeStateText.text(model.store.agentState ?? "unknown").lowercased()
    }

    /// Ask agent pre-fills the draft; only Type or Type and press Enter sends it.
    private func takePendingDraft() {
        guard canSend, let pending = host.pendingComposerDraft else { return }
        draft = pending
        host.pendingComposerDraft = nil
    }

    private var enterRuleText: String {
        if model.store.canSubmit {
            return "Enter is on now. Type and press Enter sends the message with Enter."
        }
        return "Enter is off now. Type adds the message without Enter."
    }

    // MARK: Overflow menu

    private var overflowMenu: some View {
        Menu {
            Toggle(isOn: $showThinking) {
                Label("Show thinking", systemImage: "brain")
            }
            Toggle(isOn: $selectText) {
                Label("Select text", systemImage: "text.cursor")
            }
            if !diffFiles.isEmpty {
                Divider()
                Button {
                    showReview = true
                } label: {
                    Label("Review changes", systemImage: "doc.text.magnifyingglass")
                }
            }
        } label: {
            Image(systemName: "ellipsis.circle")
                .frame(minWidth: Theme.tapTarget, minHeight: Theme.tapTarget)
        }
        .accessibilityLabel("Chat actions")
        .accessibilityHint("Show thinking, select text, or review changes.")
    }

    private func send(submit: Bool) {
        guard !sending else { return }
        sending = true
        Task {
            do {
                try await model.send(draft, submit: submit)
                draft = ""
                error = nil
                Announce.say(submit ? "Message typed and Enter pressed." : "Message typed without Enter.")
            } catch {
                self.error = RemoteError.describe(error)
                Announce.say(self.error ?? "")
            }
            sending = false
        }
    }
}

private struct ChatScrollMetrics: Equatable {
    var bottom: CGFloat = 0
    var contentHeight: CGFloat = 0
    var offset: CGFloat = 0
}

private struct ChatScrollMetricsKey: PreferenceKey {
    static var defaultValue = ChatScrollMetrics()
    static func reduce(value: inout ChatScrollMetrics, nextValue: () -> ChatScrollMetrics) {
        value = nextValue()
    }
}

/// One chat turn as a bubble, a compact tool card, a diff card or a notice.
private struct TurnView: View, Equatable {
    let turn: ChatTurn
    let selectText: Bool
    let project: String?
    let room: String?

    static func == (lhs: TurnView, rhs: TurnView) -> Bool {
        lhs.turn == rhs.turn && lhs.selectText == rhs.selectText
            && lhs.project == rhs.project && lhs.room == rhs.room
    }

    var body: some View {
        switch turn.role {
        case "user":
            HStack {
                Spacer(minLength: 40)
                bubble(turn.text ?? "", color: Theme.bubbleUser)
            }
        case "assistant":
            copyWhole(
                selectable(
                    ChatProseView(text: turn.text ?? "", project: project, room: room)
                        .frame(maxWidth: .infinity, alignment: .leading)
                ),
                turn.text ?? ""
            )
        case "thinking":
            compactNote(
                turn.text ?? "",
                icon: "brain",
                label: "Thinking",
                style: .footnote.italic()
            )
        case "tool":
            ToolTurnView(tool: turn.tool, selectText: selectText)
        case "diff":
            DiffSummaryCard(
                path: turn.path ?? "Diff",
                unified: turn.unified ?? ""
            )
        default:
            compactNote(
                turn.text ?? "",
                icon: "bell",
                label: "Notice",
                style: .footnote
            )
        }
    }

    private func bubble(_ text: String, color: Color) -> some View {
        copyWhole(
            selectable(
                Text(LinkText.attributed(text, project: project, room: room))
                    .font(.body)
                    .foregroundStyle(Theme.textPrimary)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 9)
                    .background(color, in: RoundedRectangle(cornerRadius: Theme.Radius.card, style: .continuous))
            ),
            text
        )
    }

    private func compactNote(_ text: String, icon: String, label: String, style: Font) -> some View {
        copyWhole(
            selectable(
                Card(padding: 10) {
                    VStack(alignment: .leading, spacing: 4) {
                        Label(label, systemImage: icon)
                            .font(.caption.weight(.semibold))
                            .foregroundStyle(Theme.textSecondary)
                        Text(text)
                            .font(style)
                            .foregroundStyle(Theme.textSecondary)
                    }
                }
            ),
            text
        )
    }

    /// In Select text mode, long press selects part of the text; otherwise
    /// scrolling stays the normal gesture.
    @ViewBuilder
    private func selectable(_ content: some View) -> some View {
        if selectText {
            content.textSelection(.enabled)
        } else {
            content
        }
    }

    /// Copy all of the text from a context menu when not in Select text mode.
    @ViewBuilder
    private func copyWhole(_ content: some View, _ text: String) -> some View {
        if selectText {
            content
        } else {
            content.contextMenu {
                Button {
                    UIPasteboard.general.setItems(
                        [[UIPasteboard.typeAutomatic: text]],
                        options: [UIPasteboard.OptionsKey.localOnly: true]
                    )
                    Announce.say("Copied.")
                } label: {
                    Label("Copy", systemImage: "doc.on.doc")
                }
            }
        }
    }

}

/// Compact tool card: summary row is always visible; details expand on tap.
private struct ToolTurnView: View {
    let tool: ChatTool?
    let selectText: Bool
    @State private var expanded = false

    var body: some View {
        if let tool {
            VStack(alignment: .leading, spacing: 0) {
                Button {
                    expanded.toggle()
                } label: {
                    HStack(spacing: 8) {
                        Image(systemName: tool.error == true ? "xmark.octagon.fill" : "wrench.and.screwdriver.fill")
                            .font(.subheadline)
                            .foregroundStyle(tool.error == true ? Theme.danger : Theme.info)
                            .accessibilityHidden(true)
                        VStack(alignment: .leading, spacing: 1) {
                            Text(tool.name)
                                .font(.subheadline.weight(.semibold))
                                .foregroundStyle(Theme.textPrimary)
                            if let summary = tool.summary, !summary.isEmpty {
                                Text(summary)
                                    .font(.caption)
                                    .foregroundStyle(Theme.textSecondary)
                                    .lineLimit(1)
                            }
                        }
                        Spacer(minLength: 4)
                        StatusBadge(
                            text: tool.error == true ? "Failed" : "Done",
                            icon: tool.error == true ? "xmark" : "checkmark",
                            tone: tool.error == true ? .danger : .neutral
                        )
                        Image(systemName: expanded ? "chevron.up" : "chevron.down")
                            .font(.caption.weight(.semibold))
                            .foregroundStyle(Theme.textSecondary)
                            .accessibilityHidden(true)
                    }
                    .padding(.horizontal, 10)
                    .padding(.vertical, 8)
                    .frame(minHeight: Theme.tapTarget)
                    .contentShape(Rectangle())
                }
                .buttonStyle(PressableButtonStyle())
                .accessibilityLabel("\(tool.name), \(tool.error == true ? "failed" : "done"). \(tool.summary ?? "")")
                .accessibilityHint(expanded ? "Collapses details." : "Expands input and result.")

                if expanded {
                    let text = [tool.inputPreview, tool.resultPreview]
                        .compactMap { $0 }
                        .joined(separator: "\n")
                    Divider().overlay(Theme.separator)
                    VStack(alignment: .leading, spacing: 6) {
                        if let input = tool.inputPreview, !input.isEmpty {
                            Text("Input")
                                .font(.caption.weight(.semibold))
                                .foregroundStyle(Theme.textSecondary)
                            Text(input)
                                .font(.themeMono(.caption))
                                .foregroundStyle(Theme.textPrimary)
                                .textSelection(.enabled)
                        }
                        if let result = tool.resultPreview {
                            Text("Result")
                                .font(.caption.weight(.semibold))
                                .foregroundStyle(Theme.textSecondary)
                            Text(result)
                                .font(.themeMono(.caption))
                                .foregroundStyle(tool.error == true ? Theme.danger : Theme.textPrimary)
                                .textSelection(.enabled)
                        }
                    }
                    .padding(10)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(Theme.codeBackground)
                    .contextMenu {
                        Button {
                            UIPasteboard.general.setItems(
                                [[UIPasteboard.typeAutomatic: text]],
                                options: [UIPasteboard.OptionsKey.localOnly: true]
                            )
                            Announce.say("Copied.")
                        } label: {
                            Label("Copy details", systemImage: "doc.on.doc")
                        }
                    }
                }
            }
            .background(Theme.surface, in: RoundedRectangle(cornerRadius: Theme.Radius.small, style: .continuous))
            .overlay(
                RoundedRectangle(cornerRadius: Theme.Radius.small, style: .continuous)
                    .strokeBorder(Theme.cardBorder, lineWidth: 1)
            )
            .clipShape(RoundedRectangle(cornerRadius: Theme.Radius.small, style: .continuous))
        }
    }
}
