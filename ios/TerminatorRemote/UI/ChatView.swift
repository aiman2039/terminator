import SwiftUI

/// The agent chat of one session, from the agent's own conversation file.
/// Read only in View; Full control adds the composer. Send types without
/// Enter; only Send and submit presses Enter, bound to the state shown.
struct ChatView: View {
    @ObservedObject var model: ChatModel
    @ObservedObject var host: HostClient
    let canSend: Bool
    @EnvironmentObject private var links: LinkCoordinator
    @State private var showThinking = false
    @State private var selectText = false
    @State private var draft = ""
    @State private var error: String?
    @State private var sending = false

    /// An open permission prompt of this session that the iPhone may answer.
    private var prompt: Notice? {
        host.notices.first { $0.session == model.session.id && host.canAnswer($0) }
    }

    var body: some View {
        VStack(spacing: 0) {
            ScrollViewReader { proxy in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 10) {
                        ForEach(model.store.visible(showThinking: showThinking)) { turn in
                            TurnView(
                                turn: turn,
                                selectText: selectText,
                                project: model.session.project,
                                room: host.id
                            )
                            .id(turn.index)
                        }
                        if let ended = model.store.ended {
                            Text(TermErrorText.ended(ended)).font(.footnote).foregroundStyle(.secondary)
                        }
                    }
                    .padding()
                }
                .onChange(of: model.store.turns.count) { _, _ in
                    if let last = model.store.visible(showThinking: showThinking).last {
                        proxy.scrollTo(last.index, anchor: .bottom)
                    }
                }
            }
            if let prompt {
                NavigationLink {
                    PermissionView(notice: prompt).environmentObject(host)
                } label: {
                    Label(AgentName.title(prompt), systemImage: "hand.raised.fill")
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(10)
                        .background(.orange.opacity(0.2))
                }
            }
            if canSend { composer }
        }
        .environment(\.openURL, links.openURLAction(project: model.session.project, room: host.id))
        .onAppear { takePendingDraft() }
        .onChange(of: host.pendingComposerDraft) { _, _ in takePendingDraft() }
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Toggle(isOn: $selectText) { Image(systemName: "text.cursor") }
                    .accessibilityLabel("Select text")
            }
            ToolbarItem(placement: .topBarTrailing) {
                Toggle(isOn: $showThinking) { Image(systemName: "brain") }
                    .accessibilityLabel("Show thinking")
            }
        }
    }

    private var composer: some View {
        VStack(alignment: .leading, spacing: 6) {
            if let error { Text(error).font(.footnote).foregroundStyle(.red) }
            TextField("Message", text: $draft, axis: .vertical)
                .lineLimit(1...6)
                .textFieldStyle(.roundedBorder)
            HStack {
                Text(stateText).font(.caption).foregroundStyle(.secondary)
                Spacer()
                Button("Send") { send(submit: false) }
                    .disabled(sending || ChatText.clean(draft) == nil)
                Button("Send and submit") { send(submit: true) }
                    .buttonStyle(.borderedProminent)
                    .disabled(sending || ChatText.clean(draft) == nil || !model.store.canSubmit)
            }
        }
        .padding(10)
        .background(.bar)
    }

    private var stateText: String {
        (model.store.agentState ?? "unknown").replacingOccurrences(of: "_", with: " ")
    }

    /// Ask agent pre-fills the draft; only Send or Send and submit sends it.
    private func takePendingDraft() {
        guard canSend, let pending = host.pendingComposerDraft else { return }
        draft = pending
        host.pendingComposerDraft = nil
    }

    private func send(submit: Bool) {
        sending = true
        Task {
            do {
                try await model.send(draft, submit: submit)
                draft = ""
                error = nil
            } catch {
                self.error = RemoteError.describe(error)
            }
            sending = false
        }
    }
}

/// One chat turn as a bubble, a tool card, a diff or a notice.
private struct TurnView: View {
    let turn: ChatTurn
    let selectText: Bool
    let project: String?
    let room: String?
    @State private var expanded = false

    var body: some View {
        switch turn.role {
        case "user":
            HStack {
                Spacer(minLength: 40)
                bubble(turn.text ?? "", color: .accentColor.opacity(0.2))
            }
        case "assistant":
            bubble(turn.text ?? "", color: Color.secondary.opacity(0.12))
        case "thinking":
            copyWhole(
                selectable(Text(turn.text ?? "").font(.footnote).italic().foregroundStyle(.secondary)),
                turn.text ?? ""
            )
        case "tool":
            tool
        case "diff":
            DisclosureGroup(turn.path ?? "Diff") {
                copyWhole(
                    selectable(Text(turn.unified ?? "").font(.system(.caption, design: .monospaced))),
                    turn.unified ?? ""
                )
            }
        default:
            copyWhole(
                selectable(Text(turn.text ?? "").font(.footnote).foregroundStyle(.secondary)),
                turn.text ?? ""
            )
        }
    }

    private func bubble(_ text: String, color: Color) -> some View {
        copyWhole(
            selectable(
                Text(LinkText.attributed(text, project: project, room: room))
                    .padding(10)
                    .background(color, in: RoundedRectangle(cornerRadius: 12))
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
                Button { copy(text) } label: { Label("Copy", systemImage: "doc.on.doc") }
            }
        }
    }

    private func copy(_ text: String) {
        UIPasteboard.general.string = text
    }

    @ViewBuilder private var tool: some View {
        if let tool = turn.tool {
            DisclosureGroup(isExpanded: $expanded) {
                let text = [tool.inputPreview, tool.resultPreview]
                    .compactMap { $0 }
                    .joined(separator: "\n")
                copyWhole(
                    selectable(
                        VStack(alignment: .leading, spacing: 6) {
                            if let input = tool.inputPreview, !input.isEmpty {
                                Text(input).font(.system(.caption, design: .monospaced))
                            }
                            if let result = tool.resultPreview {
                                Text(result).font(.system(.caption, design: .monospaced))
                                    .foregroundStyle(tool.error == true ? .red : .primary)
                            }
                        }
                    ),
                    text
                )
            } label: {
                Label("\(tool.name) \(tool.summary ?? "")", systemImage: tool.error == true ? "xmark.octagon" : "wrench")
                    .font(.callout)
                    .lineLimit(1)
            }
        }
    }

}
