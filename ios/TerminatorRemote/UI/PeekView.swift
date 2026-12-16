import SwiftUI

/// Read-only screen snapshot of the notice's terminal. Nothing is sent to the terminal.
struct PeekView: View {
    @EnvironmentObject private var client: RemoteClient
    @Environment(\.dismiss) private var dismiss
    let notice: Notice
    @State private var screen: String?
    @State private var error: String?
    @State private var replying = false

    var body: some View {
        ScrollView([.vertical, .horizontal]) {
            if let screen {
                Text(screen)
                    .font(.system(.caption, design: .monospaced))
                    .textSelection(.enabled)
                    .fixedSize()
                    .padding()
                    .frame(maxWidth: .infinity, alignment: .leading)
            } else if let error {
                Text(error).foregroundStyle(.red).padding()
            } else {
                ProgressView().padding()
            }
        }
        .navigationTitle(notice.agent)
        .navigationBarTitleDisplayMode(.inline)
        .task { await load() }
        .refreshable { await load() }
        .toolbar {
            ToolbarItemGroup(placement: .bottomBar) {
                Button("Reply") { replying = true }
                Spacer()
                Button("Snooze 15 min") { run { try await client.snooze(notice) } }
                Button("Dismiss", role: .destructive) { run { try await client.dismiss(notice) } }
            }
        }
        .sheet(isPresented: $replying) { ReplySheet(notice: notice) }
    }

    private func load() async {
        do {
            screen = try await client.peek(notice)
            error = nil
        } catch {
            self.error = RemoteClient.describe(error)
        }
    }

    private func run(_ work: @escaping () async throws -> Void) {
        Task {
            do {
                try await work()
                dismiss()
            } catch {
                self.error = RemoteClient.describe(error)
            }
        }
    }
}
