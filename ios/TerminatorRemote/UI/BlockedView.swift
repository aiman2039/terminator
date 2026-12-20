import SwiftUI

/// Shown for a pairing that an older version blocked for good (key change or
/// removal) and whose push secrets it deleted. The app does not connect to it
/// again; Forget pairing is the only way out.
struct BlockedView: View {
    @EnvironmentObject private var hosts: HostsModel
    let host: HostClient
    let block: PairingBlock
    @State private var confirmForget = false

    private var icon: String {
        block == .daemonKeyChanged ? "exclamationmark.shield.fill" : "iphone.slash"
    }

    private var tone: Tone {
        block == .daemonKeyChanged ? .danger : .warning
    }

    var body: some View {
        ScrollView {
            VStack(spacing: Theme.Spacing.large) {
                Image(systemName: icon)
                    .font(.largeTitle)
                    .foregroundStyle(tone.foreground)
                    .accessibilityHidden(true)
                    .frame(width: 84, height: 84)
                    .background(tone.background, in: Circle())
                Text(block.title)
                    .font(.title2.weight(.bold))
                    .foregroundStyle(Theme.textPrimary)
                    .multilineTextAlignment(.center)
                Text(block.message)
                    .font(.body)
                    .foregroundStyle(Theme.textSecondary)
                    .multilineTextAlignment(.center)
                Text("This iPhone does not connect to \(host.name) any more.")
                    .font(.footnote)
                    .foregroundStyle(Theme.textSecondary)
                    .multilineTextAlignment(.center)
                Button("Forget pairing", role: .destructive) { confirmForget = true }
                    .buttonStyle(DestructiveButtonStyle(fullWidth: true))
                    .accessibilityHint("Removes this computer from the iPhone. This cannot be undone.")
            }
            .padding(Theme.Spacing.section)
            .frame(maxWidth: .infinity)
        }
        .background(Theme.groupedBackground)
        .confirmationDialog("Forget \(host.name)?", isPresented: $confirmForget, titleVisibility: .visible) {
            Button("Forget pairing", role: .destructive) {
                let lastHostPush = hosts.hosts.count == 1 && PushRegistration.enabled
                Task {
                    if lastHostPush {
                        await PushRegistration.disable()
                    }
                    await hosts.forget(host)
                }
            }
        } message: {
            Text("You'll also need to remove this iPhone in Terminator on the computer.")
        }
        .accessibilityElement(children: .contain)
    }
}
