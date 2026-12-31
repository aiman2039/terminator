import SwiftUI
import UIKit

/// The agent chat of one session, from the agent's own conversation file.
/// Read only in View; Full control adds the composer. Send presses
/// Enter, bound to the state shown, but never at a permission prompt.
struct ChatView: View {
    @ObservedObject var model: ChatModel
    @ObservedObject var host: HostClient
    let canSend: Bool
    @EnvironmentObject private var links: LinkCoordinator
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.scenePhase) private var scenePhase
    @State private var showThinking = false
    @State private var reader: ReplySnapshot?
    @State private var selectText = false
    /// The unsent text; the computer's client keeps it across panes.
    @ObservedObject private var saved: ChatDraft
    @State private var error: String?
    @State private var sentCount = 0
    @State private var follow = ChatFollowState()
    @State private var finding = false
    @State private var findQuery = ""
    @State private var find = ChatFind()
    /// A match to scroll to, taken by the scroll view.
    @State private var findTarget: UInt64?
    @State private var textSize = ChatTextSize.load()
    @State private var diffFiles: [DiffFile] = []
    @State private var showReview = false
    @StateObject private var dictation = DictationController()
    @State private var dictated = DictationDraft()
    @FocusState private var composerFocused: Bool

    init(model: ChatModel, host: HostClient, canSend: Bool) {
        self.model = model
        self.host = host
        self.canSend = canSend
        saved = host.chatDraft(session: model.session.id)
    }

    private var draft: String {
        get { saved.text }
        nonmutating set { saved.text = newValue }
    }

    private var sending: Bool { saved.sending }

    private var visibleTurns: [ChatTurn] {
        model.store.visible(showThinking: showThinking)
    }

    var body: some View {
        VStack(spacing: 0) {
            if finding {
                ChatFindBar(
                    query: $findQuery,
                    label: find.label,
                    hasMatches: !find.matches.isEmpty,
                    previous: { findTarget = find.previous() },
                    next: { findTarget = find.next() },
                    close: closeFind
                )
            }
            chatScroll
                .dynamicTypeSize(textSize.dynamicTypeSizes)
            if canSend {
                composer
                    .onChange(of: model.store.ended) { _, _ in
                        if model.store.ended != nil {
                            composerFocused = false
                            stopDictation()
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
        .onDisappear {
            stopDictation()
            saved.hidden()
        }
        .onChange(of: scenePhase) { _, phase in
            if phase != .active { stopDictation() }
        }
        .onChange(of: host.pendingComposerDraft) { _, _ in takePendingDraft() }
        .onChange(of: composerFocused) { _, focused in
            // Typing takes over from dictation; its updates would replace typed text.
            if focused && dictated.active { stopDictation() }
        }
        .onChange(of: dictation.transcript) { _, text in
            // Applied by session, not by listening: the final text arrives
            // in the same update that ends listening.
            if let next = dictated.apply(text) { draft = next }
        }
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Button {
                    reader = ReplySnapshot(turns: visibleTurns, running: model.store.agentState == "running")
                } label: {
                    Label("Reader mode", systemImage: "book")
                }
            }
            ToolbarItem(placement: .topBarTrailing) {
                overflowMenu
            }
        }
        .sheet(item: $reader) { snapshot in
            ReplyReader(snapshot: snapshot)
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
        .onChange(of: findQuery) { _, query in
            findTarget = find.search(query, in: visibleTurns)
            if !find.isEmpty { Announce.say(find.label) }
        }
        .onChange(of: model.store.revision) { _, _ in find.refresh(visibleTurns) }
        .onChange(of: showThinking) { _, _ in find.refresh(visibleTurns) }
        .onChange(of: textSize) { _, size in
            size.save()
            Announce.say("Chat text size \(size.title).")
        }
    }

    private func closeFind() {
        finding = false
        findQuery = ""
        find = ChatFind()
    }

    private func copyAll() {
        let text = ChatTranscriptText.text(model.store.visible(showThinking: false))
        guard !text.isEmpty else {
            links.showToast("No text to copy.")
            return
        }
        LocalPasteboard.string = text
        Announce.say("Chat copied.")
        links.showToast("Copied.")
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
                                        highlighted: finding && find.current == turn.index,
                                        project: model.session.project,
                                        room: host.id
                                    )
                                    .equatable()
                                    .id(turn.index)
                                    .onAppear { saved.turnShown(turn.index) }
                                    .onDisappear { saved.turnHidden(turn.index) }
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
                        saved.scrolled(nearBottom: follow.isNearBottom)
                    }
                    .onAppear {
                        // Back from Terminal: stay at the turn the user was reading.
                        if let turn = saved.returnTurn(in: visibleTurns) {
                            follow.returned(turns: visibleTurns)
                            DispatchQueue.main.async { proxy.scrollTo(turn, anchor: .top) }
                        } else if follow.appeared(turns: visibleTurns) {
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
                    .onChange(of: findTarget) { _, target in
                        guard let target else { return }
                        findTarget = nil
                        if reduceMotion {
                            proxy.scrollTo(target, anchor: .center)
                        } else {
                            withAnimation(.default) { proxy.scrollTo(target, anchor: .center) }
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
        VStack(alignment: .leading, spacing: 6) {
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
            HStack(alignment: .bottom, spacing: 6) {
                TextField("Message", text: $saved.text, axis: .vertical)
                    .lineLimit(1...6)
                    .font(.body)
                    .focused($composerFocused)
                    .submitLabel(.send)
                    .onChange(of: draft) { old, new in
                        // Typing takes over even when the keyboard was already up.
                        if dictated.isUserEdit(new) { stopDictation() }
                        returnPressed(old: old, new: new)
                    }
                    .padding(.leading, 14)
                    .padding(.trailing, 4)
                    .padding(.vertical, 9)
                    .accessibilityLabel("Message")
                    .accessibilityHint("Return sends the message.")
                micButton
                sendButton
            }
            .padding(3)
            .background(Theme.surface, in: RoundedRectangle(cornerRadius: 22, style: .continuous))
            .overlay(
                RoundedRectangle(cornerRadius: 22, style: .continuous)
                    .strokeBorder(Theme.cardBorder, lineWidth: 1)
            )
            if hasDraft {
                HStack(spacing: 6) {
                    if sending { ProgressView().controlSize(.mini) }
                    Text(sendHint)
                        .font(.caption)
                        .foregroundStyle(Theme.textSecondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
                .padding(.horizontal, 10)
            }
        }
        .padding(.horizontal, Theme.Spacing.medium)
        .padding(.vertical, 8)
        .background(.bar)
        .sensoryFeedback(.success, trigger: sentCount)
    }

    private var hasDraft: Bool { ChatText.clean(draft) != nil }

    /// Enter goes with the message, except at a permission prompt.
    private var submits: Bool { model.canSubmit }

    private var sendHint: String {
        if submits {
            return model.store.agentState == "running"
                ? "The agent is working and gets this message next. Hold ↑ to type without Enter."
                : "Return or ↑ sends with Enter. Hold ↑ to type without Enter."
        }
        return "Agent is \(stateText). This only types the text: press Enter in Terminal to send it."
    }

    private var micButton: some View {
        Button {
            if dictation.listening {
                stopDictation()
            } else {
                dictated.begin(draft: draft)
                Task { await dictation.start() }
            }
        } label: {
            Image(systemName: dictation.listening ? "stop.circle.fill" : "mic.fill")
                .font(.body.weight(.semibold))
                .foregroundStyle(dictation.listening ? Theme.danger : Theme.textSecondary)
                .frame(width: 36, height: Theme.tapTarget - 4)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(dictation.listening ? "Stop dictation" : "Dictate")
        .accessibilityHint("Dictates into the message draft. It never sends the message.")
    }

    private var sendButton: some View {
        Button {
            send(submit: submits)
        } label: {
            Image(systemName: submits ? "arrow.up" : "text.cursor")
                .font(.body.weight(.bold))
                .foregroundStyle(Color.white)
                .frame(width: 34, height: 34)
                .background(hasDraft && !sending ? Theme.accent : Theme.textTertiary, in: Circle())
                .frame(width: Theme.tapTarget - 4, height: Theme.tapTarget - 4)
                .contentShape(Rectangle())
        }
        .buttonStyle(PressableButtonStyle())
        .disabled(sending || !hasDraft)
        .contextMenu {
            Button { send(submit: false) } label: {
                Label("Type without Enter", systemImage: "text.cursor")
            }
            Button { send(submit: true) } label: {
                Label("Type and press Enter", systemImage: "return")
            }
            .disabled(!submits)
        }
        .accessibilityLabel(submits ? "Send" : "Type")
        .accessibilityHint(submits
            ? "Types the message and presses Enter. Other options in the actions menu."
            : "Types the message without Enter. Enter is not possible in this agent state.")
        .accessibilityActions {
            Button("Type without Enter") { send(submit: false) }
        }
    }

    private var stateText: String {
        NoticeStateText.text(model.store.agentState ?? "unknown").lowercased()
    }

    private func stopDictation() {
        dictation.stop()
        dictated.end()
    }

    /// Ask agent pre-fills the draft; only Type or Type and press Enter sends it.
    private func takePendingDraft() {
        guard canSend, let pending = host.pendingComposerDraft else { return }
        saved.add(pending)
        host.pendingComposerDraft = nil
    }

    // MARK: Overflow menu

    private var overflowMenu: some View {
        Menu {
            Button {
                finding = true
            } label: {
                Label("Find", systemImage: "magnifyingglass")
            }
            Button {
                copyAll()
            } label: {
                Label("Copy All Text", systemImage: "doc.on.doc")
            }
            Picker(selection: $textSize) {
                ForEach(ChatTextSize.allCases) { Text($0.title).tag($0) }
            } label: {
                Label("Text Size", systemImage: "textformat.size")
            }
            .pickerStyle(.menu)
            Divider()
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
        .accessibilityHint("Find, copy all, text size, show thinking, select text, or review changes.")
    }

    /// The keyboard's Return key (one newline typed at the end) sends the
    /// draft like the send button; pasted multi-line text is kept.
    private func returnPressed(old: String, new: String) {
        guard new.count == old.count + 1, new.hasSuffix("\n"), new.dropLast() == old[...] else { return }
        draft = old
        if !sending, ChatText.clean(old) != nil { send(submit: submits) }
    }

    private func send(submit: Bool) {
        guard !sending else { return }
        stopDictation()
        Task {
            do {
                try await saved.send { try await model.send($0, submit: submit) }
                error = nil
                sentCount += 1
                Announce.say(submit ? "Message typed and Enter pressed." : "Message typed without Enter.")
            } catch {
                self.error = RemoteError.describe(error)
                Announce.say(self.error ?? "")
            }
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
    /// The current Find match.
    let highlighted: Bool
    let project: String?
    let room: String?

    static func == (lhs: TurnView, rhs: TurnView) -> Bool {
        lhs.turn == rhs.turn && lhs.selectText == rhs.selectText && lhs.highlighted == rhs.highlighted
            && lhs.project == rhs.project && lhs.room == rhs.room
    }

    var body: some View {
        content
            .padding(highlighted ? 4 : 0)
            .overlay {
                if highlighted {
                    RoundedRectangle(cornerRadius: Theme.Radius.card, style: .continuous)
                        .strokeBorder(Theme.accent, lineWidth: 2)
                }
            }
            .accessibilityAddTraits(highlighted ? .isSelected : [])
    }

    @ViewBuilder private var content: some View {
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
                bubbleText(text)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 9)
                    .background(color, in: RoundedRectangle(cornerRadius: Theme.Radius.card, style: .continuous))
            ),
            text
        )
    }

    /// A typed message stays as typed; one with a table (a pasted report) gets
    /// the same blocks as an agent message.
    @ViewBuilder private func bubbleText(_ text: String) -> some View {
        if MarkdownBlocks.hasTable(text) {
            ChatProseView(text: text, project: project, room: room)
        } else {
            Text(ChatInline.attributed(text, project: project, room: room))
                .font(.body)
                .foregroundStyle(Theme.textPrimary)
        }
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
                    LocalPasteboard.string = text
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
                            LocalPasteboard.string = text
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

private extension ChatTextSize {
    /// Every size for System (the iPhone's own setting stays in effect),
    /// else just the chosen one.
    var dynamicTypeSizes: ClosedRange<DynamicTypeSize> {
        let fixed: DynamicTypeSize
        switch self {
        case .system: return DynamicTypeSize.xSmall...DynamicTypeSize.accessibility5
        case .small: fixed = .small
        case .medium: fixed = .medium
        case .large: fixed = .large
        case .xLarge: fixed = .xLarge
        case .xxLarge: fixed = .xxLarge
        case .xxxLarge: fixed = .xxxLarge
        case .huge: fixed = .accessibility2
        }
        return fixed...fixed
    }
}
