import SwiftUI

/// One line of text, typed on the computer without Enter.
struct ReplySheet: View {
    @EnvironmentObject private var client: RemoteClient
    @Environment(\.dismiss) private var dismiss
    let notice: Notice
    @State private var text = ""
    @State private var sending = false
    @State private var error: String?

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextField("Reply", text: $text)
                        .onChange(of: text) { _, value in
                            let clean = ReplyText.sanitize(value)
                            if clean != value { text = clean }
                        }
                        .submitLabel(.done)
                } header: {
                    Text("\(notice.agent) · \(notice.project)")
                } footer: {
                    Text("\(ReplyText.byteCount(text)) / \(ReplyText.maxBytes) bytes")
                }
                Section {
                    Label("Typed without Enter", systemImage: "keyboard")
                        .font(.headline)
                    Text("The text is typed into the agent's terminal. Press Enter on the computer to send it.")
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                }
                if let error {
                    Section {
                        Text(error).foregroundStyle(.red)
                    }
                }
            }
            .navigationTitle("Reply")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Type") { send() }
                        .disabled(text.isEmpty || sending)
                }
            }
        }
        .presentationDetents([.medium])
    }

    private func send() {
        sending = true
        Task {
            do {
                try await client.reply(notice, text: text)
                dismiss()
            } catch {
                self.error = RemoteClient.describe(error)
            }
            sending = false
        }
    }
}
