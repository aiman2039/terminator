import SwiftUI

/// One line of text, typed on the computer without Enter. The sheet opens
/// large with the field focused and a clear "Typed without Enter" note.
struct ReplySheet: View {
    @EnvironmentObject private var client: HostClient
    @Environment(\.dismiss) private var dismiss
    let notice: Notice
    var onSent: (() -> Void)? = nil
    @State private var text = ""
    @State private var sending = false
    @State private var error: String?
    @State private var detent: PresentationDetent = .large
    @FocusState private var fieldFocused: Bool

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: Theme.Spacing.large) {
                    header
                    if let error {
                        InlineBanner(
                            text: error,
                            icon: "exclamationmark.triangle.fill",
                            tone: .danger,
                            dismiss: { self.error = nil }
                        )
                    }
                    notEnterNote
                    replyField
                }
                .padding(Theme.Spacing.large)
            }
            .background(Theme.groupedBackground)
            .navigationTitle("Reply")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                        .frame(minHeight: Theme.tapTarget)
                }
            }
            .safeAreaInset(edge: .bottom) { footer }
            .task {
                try? await Task.sleep(for: .milliseconds(180))
                fieldFocused = true
            }
        }
        .presentationDetents([.medium, .large], selection: $detent)
        .presentationDragIndicator(.visible)
    }

    private var header: some View {
        VStack(alignment: .leading, spacing: 4) {
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 8) {
                    agentName
                    stateBadge
                }
                VStack(alignment: .leading, spacing: 4) {
                    agentName
                    stateBadge
                }
            }
            Text(notice.project.isEmpty ? "No project" : notice.project)
                .font(.subheadline)
                .foregroundStyle(Theme.textSecondary)
                .lineLimit(2)
        }
        .accessibilityElement(children: .combine)
        .accessibilityLabel("\(AgentName.display(notice.agent)), \(notice.project)")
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

    private var replyField: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text("Message to type")
                .font(.footnote.weight(.semibold))
                .foregroundStyle(Theme.textSecondary)
            TextField("Type a reply", text: $text, axis: .vertical)
                .lineLimit(1...4)
                .font(.body)
                .textFieldStyle(.roundedBorder)
                .focused($fieldFocused)
                .submitLabel(.send)
                .onSubmit { send() }
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .onChange(of: text) { old, value in
                    // A vertical field inserts a newline on Return instead of
                    // submitting. One typed newline at the end means Return:
                    // drop it and type the reply (still without Enter).
                    let pressedReturn = value.hasSuffix("\n") && String(value.dropLast()) == old
                    let clean = ReplyText.sanitize(value)
                    if clean != value { text = clean }
                    if pressedReturn { send() }
                }
                .accessibilityLabel("Reply text")
                .accessibilityHint("Typed into the terminal without Enter.")
            HStack {
                Spacer()
                Text("\(ReplyText.byteCount(text)) / \(ReplyText.maxBytes) bytes")
                    .font(.caption)
                    .foregroundStyle(Theme.textSecondary)
            }
        }
    }

    private var notEnterNote: some View {
        Card(padding: 12) {
            HStack(alignment: .top, spacing: 10) {
                Image(systemName: "keyboard")
                    .foregroundStyle(Theme.info)
                    .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 3) {
                    Text("Typed without Enter")
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(Theme.textPrimary)
                    Text("The text is typed into the agent's terminal. Nothing is sent. Press Enter on the computer to send it.")
                        .font(.footnote)
                        .foregroundStyle(Theme.textSecondary)
                }
            }
        }
        .accessibilityElement(children: .combine)
    }

    private var footer: some View {
        VStack(spacing: 8) {
            Button {
                send()
            } label: {
                if sending {
                    ProgressView().tint(.white)
                } else {
                    Label("Type", systemImage: "keyboard")
                }
            }
            .buttonStyle(PrimaryButtonStyle(fullWidth: true))
            .disabled(text.isEmpty || sending)
            .accessibilityHint("Types the text on the computer. Does not press Enter.")
        }
        .padding(.horizontal, Theme.Spacing.large)
        .padding(.vertical, Theme.Spacing.medium)
        .background(.bar)
    }

    private func send() {
        guard !sending, !text.isEmpty else { return }
        sending = true
        Task {
            do {
                try await client.reply(notice, text: text)
                Announce.say("Text typed without Enter.")
                sending = false
                onSent?()
                dismiss()
            } catch {
                self.error = RemoteError.describe(error)
                Announce.say(self.error ?? "")
                sending = false
            }
        }
    }
}
