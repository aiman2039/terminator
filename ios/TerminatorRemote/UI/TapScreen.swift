import SwiftUI

/// A notification tap or link on top of the app: first the wait for its
/// computer, then the notice. A session target only waits here; its own
/// screen replaces this one.
struct TapScreen: View {
    @EnvironmentObject private var hosts: HostsModel
    @Environment(\.dismiss) private var dismiss
    let target: TapTarget

    private var isOpening: Bool { hosts.opening?.id == target.id }

    var body: some View {
        NavigationStack {
            Group {
                if isOpening, let host = hosts.host(target.hostId) {
                    OpeningView(host: host, what: target.opensNotice ? "notice" : "session") {
                        hosts.cancelOpening()
                        dismiss()
                    }
                } else if case let .notice(id) = target.kind {
                    NotificationNoticeDestination(hostId: target.hostId, noticeId: id)
                        .toolbar {
                            ToolbarItem(placement: .cancellationAction) {
                                Button("Done") { dismiss() }
                                    .frame(minHeight: Theme.tapTarget)
                            }
                        }
                } else {
                    LoadingStateView(title: "Opening the session…")
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(Theme.groupedBackground)
        }
        .interactiveDismissDisabled(isOpening)
    }
}

/// "Opening the notice… Waiting for NAME". The target opens by itself when
/// the computer connects.
private struct OpeningView: View {
    @ObservedObject var host: HostClient
    let what: String
    let cancel: () -> Void

    var body: some View {
        VStack(spacing: Theme.Spacing.large) {
            VStack(spacing: Theme.Spacing.medium) {
                Image(systemName: "desktopcomputer")
                    .font(.largeTitle)
                    .foregroundStyle(Theme.accent)
                    .accessibilityHidden(true)
                Text("Opening the \(what)…")
                    .font(.title3.weight(.semibold))
                    .foregroundStyle(Theme.textPrimary)
                Text("Waiting for \(host.name).\nThe \(what) opens when it connects.")
                    .font(.subheadline)
                    .foregroundStyle(Theme.textSecondary)
                    .multilineTextAlignment(.center)
            }
            .accessibilityElement(children: .combine)
            if needsUser {
                ConnectionBanner(status: host.status, reconnect: { host.connect() })
            }
            Button("Cancel", action: cancel)
                .buttonStyle(SecondaryButtonStyle())
        }
        .padding(Theme.Spacing.section)
        .onAppear { Announce.say("Opening the \(what). Waiting for \(host.name).") }
    }

    /// The connection stopped or failed: show why, with Retry.
    private var needsUser: Bool {
        switch host.status {
        case .offline, .locked: return true
        case .idle, .connecting, .waitingForComputer, .online: return false
        }
    }
}

/// Opens the notice's session: its chat, or its terminal when it has none.
struct OpenChatButton: View {
    @EnvironmentObject private var hosts: HostsModel
    @ObservedObject var host: HostClient
    let session: String

    var body: some View {
        Button {
            hosts.open(TapTarget(hostId: host.id, kind: .session(session)))
        } label: {
            Label(host.openTitle(session: session), systemImage: "bubble.left.and.text.bubble.right")
                .fixedSize(horizontal: false, vertical: true)
        }
        .accessibilityHint("Opens the agent's session.")
    }
}
