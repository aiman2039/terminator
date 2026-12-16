import SwiftUI

/// Shown when the pairing stopped for good (key change or removal).
/// The app does not connect again; Forget pairing is the only way out.
struct BlockedView: View {
    @EnvironmentObject private var client: RemoteClient
    let block: PairingBlock
    @State private var confirmForget = false

    var body: some View {
        VStack(spacing: 20) {
            Image(systemName: block == .daemonKeyChanged ? "exclamationmark.shield.fill" : "iphone.slash")
                .font(.system(size: 56))
                .foregroundStyle(block == .daemonKeyChanged ? .red : .orange)
            Text(block.title)
                .font(.title2.bold())
                .multilineTextAlignment(.center)
            Text(block.message)
                .multilineTextAlignment(.center)
                .foregroundStyle(.secondary)
            Text("This iPhone does not connect to that computer any more.")
                .font(.footnote)
                .multilineTextAlignment(.center)
                .foregroundStyle(.secondary)
            Button("Forget pairing", role: .destructive) { confirmForget = true }
                .buttonStyle(.borderedProminent)
                .tint(.red)
        }
        .padding(32)
        .confirmationDialog("Forget this computer?", isPresented: $confirmForget, titleVisibility: .visible) {
            Button("Forget pairing", role: .destructive) {
                if PushRegistration.enabled { PushRegistration.disable() }
                client.forget()
            }
        }
    }
}
