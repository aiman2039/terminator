import SwiftUI

/// One permission prompt: Deny or Allow once, each behind Face ID.
/// The computer sends one key (never Enter) and only while the prompt is
/// provably still the one shown here; else "This request is closed".
struct PermissionView: View {
    @EnvironmentObject private var client: RemoteClient
    @Environment(\.dismiss) private var dismiss
    let notice: Notice
    @State private var sending = false
    @State private var outcome: PermissionOutcome?

    /// The live copy: a newer list can close the request while it shows.
    private var current: Notice? {
        client.notices.first { $0.id == notice.id }
    }

    private var closed: Bool {
        if outcome == .closed { return true }
        guard outcome == nil else { return false }
        return current.map { !client.canAnswer($0) || $0.permission != notice.permission } ?? true
    }

    var body: some View {
        List {
            Section {
                VStack(alignment: .leading, spacing: 8) {
                    Label(AgentName.title(notice), systemImage: "hand.raised")
                        .font(.headline)
                    if let summary = notice.permission?.summary, !summary.isEmpty {
                        Text(summary)
                            .font(.system(.callout, design: .monospaced))
                            .textSelection(.enabled)
                            .padding(8)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .background(.quaternary, in: RoundedRectangle(cornerRadius: 8))
                    }
                }
                .padding(.vertical, 4)
            }
            Section {
                LabeledContent("Tool", value: toolName)
                LabeledContent("Project", value: notice.project.isEmpty ? "—" : notice.project)
                LabeledContent("Computer", value: computerName)
            }
            if closed {
                Section {
                    Label(PermissionOutcome.closedText, systemImage: "lock")
                        .foregroundStyle(.secondary)
                }
            } else if case let .failed(text) = outcome {
                Section {
                    Text(text).foregroundStyle(.red)
                }
            }
            Section {
                Text("Allow once presses the agent's allow-once key. Deny presses Esc. Enter is never pressed.")
                    .font(.footnote)
                    .foregroundStyle(.secondary)
            }
        }
        .navigationTitle("Permission")
        .navigationBarTitleDisplayMode(.inline)
        .safeAreaInset(edge: .bottom) { buttons }
        .overlay(alignment: .top) { toast }
        .animation(.default, value: outcome)
    }

    private var toolName: String {
        let tool = notice.permission?.tool ?? ""
        return tool.isEmpty ? "—" : tool
    }

    private var computerName: String {
        guard let pairing = client.pairing else { return "—" }
        return "Paired computer (\(pairing.roomId.prefix(6)))"
    }

    private var buttons: some View {
        HStack(spacing: 12) {
            Button(role: .destructive) { send(.deny) } label: {
                Text("Deny").frame(maxWidth: .infinity)
            }
            .buttonStyle(.bordered)
            Button { send(.allowOnce) } label: {
                Text("Allow once").frame(maxWidth: .infinity)
            }
            .buttonStyle(.borderedProminent)
        }
        .controlSize(.large)
        .disabled(sending || closed || isDone)
        .padding()
        .background(.bar)
    }

    private var isDone: Bool {
        if case .done = outcome { return true }
        return false
    }

    @ViewBuilder private var toast: some View {
        if case let .done(text) = outcome {
            Label(text, systemImage: "checkmark.circle.fill")
                .padding(.horizontal, 16)
                .padding(.vertical, 10)
                .background(.thinMaterial, in: Capsule())
                .padding(.top, 8)
                .transition(.move(edge: .top).combined(with: .opacity))
        }
    }

    private func send(_ choice: PermissionChoice) {
        sending = true
        Task {
            do {
                try await client.answer(current ?? notice, choice)
                outcome = .done(choice.doneText)
                try? await Task.sleep(for: .seconds(1.2))
                dismiss()
            } catch {
                outcome = PermissionOutcome.from(error: error)
            }
            sending = false
        }
    }
}
