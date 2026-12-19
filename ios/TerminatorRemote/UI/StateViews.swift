import SwiftUI

/// Centered loading state with a clear plain-text message.
struct LoadingStateView: View {
    var title = "Loading…"
    var message: String? = nil

    var body: some View {
        VStack(spacing: Theme.Spacing.medium) {
            ProgressView()
            Text(title)
                .font(.headline)
                .foregroundStyle(Theme.textPrimary)
            if let message {
                Text(message)
                    .font(.subheadline)
                    .foregroundStyle(Theme.textSecondary)
                    .multilineTextAlignment(.center)
            }
        }
        .padding(Theme.Spacing.section)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .accessibilityElement(children: .combine)
        .accessibilityLabel(Text(title))
        .accessibilityValue(Text(message ?? ""))
    }
}

/// Empty state with a plain explanation and an optional action.
struct EmptyStateView: View {
    var icon: String = "tray"
    let title: String
    var message: String? = nil
    var actionTitle: String? = nil
    var action: (() -> Void)? = nil

    var body: some View {
        VStack(spacing: Theme.Spacing.medium) {
            Image(systemName: icon)
                .font(.largeTitle)
                .foregroundStyle(Theme.textSecondary)
                .accessibilityHidden(true)
            Text(title)
                .font(.headline)
                .foregroundStyle(Theme.textPrimary)
                .multilineTextAlignment(.center)
            if let message {
                Text(message)
                    .font(.subheadline)
                    .foregroundStyle(Theme.textSecondary)
                    .multilineTextAlignment(.center)
            }
            if let actionTitle, let action {
                Button(actionTitle, action: action)
                    .buttonStyle(SecondaryButtonStyle())
            }
        }
        .padding(Theme.Spacing.section)
        .frame(maxWidth: .infinity)
    }
}

/// Error state with Try again and an optional second action (for example Take control).
struct ErrorStateView: View {
    var title = "Something went wrong"
    let message: String
    var retryTitle: String? = "Try again"
    var retry: (() -> Void)? = nil
    var secondaryTitle: String? = nil
    var secondary: (() -> Void)? = nil

    var body: some View {
        VStack(spacing: Theme.Spacing.medium) {
            Image(systemName: "exclamationmark.triangle.fill")
                .font(.largeTitle)
                .foregroundStyle(Theme.warning)
                .accessibilityHidden(true)
            Text(title)
                .font(.headline)
                .foregroundStyle(Theme.textPrimary)
                .multilineTextAlignment(.center)
            Text(message)
                .font(.subheadline)
                .foregroundStyle(Theme.textSecondary)
                .multilineTextAlignment(.center)
            if let secondaryTitle, let secondary {
                Button(secondaryTitle, action: secondary)
                    .buttonStyle(PrimaryButtonStyle())
            }
            if let retryTitle, let retry {
                if secondaryTitle == nil {
                    Button(retryTitle, action: retry)
                        .buttonStyle(PrimaryButtonStyle())
                } else {
                    Button(retryTitle, action: retry)
                        .buttonStyle(SecondaryButtonStyle())
                }
            }
        }
        .padding(Theme.Spacing.section)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .accessibilityElement(children: .contain)
    }
}

/// Inline banner for errors, warnings and status messages. It stays above
/// stale content instead of replacing it.
struct InlineBanner: View {
    let text: String
    var icon: String = "info.circle.fill"
    var tone: Tone = .info
    var actionTitle: String? = nil
    var action: (() -> Void)? = nil
    var dismiss: (() -> Void)? = nil

    var body: some View {
        HStack(alignment: .center, spacing: 10) {
            Image(systemName: icon)
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(tone.foreground)
                .accessibilityHidden(true)
            Text(text)
                .font(.subheadline)
                .foregroundStyle(Theme.textPrimary)
                .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 4)
            if let actionTitle, let action {
                Button(actionTitle, action: action)
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(tone.foreground)
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(minHeight: Theme.tapTarget)
                    .buttonStyle(PressableButtonStyle())
            }
            if let dismiss {
                Button(action: dismiss) {
                    Image(systemName: "xmark")
                        .font(.caption.weight(.bold))
                        .foregroundStyle(Theme.textSecondary)
                        .frame(minWidth: Theme.tapTarget, minHeight: Theme.tapTarget)
                        .contentShape(Rectangle())
                }
                .buttonStyle(PressableButtonStyle())
                .accessibilityLabel("Dismiss message")
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 6)
        .background(tone.background, in: RoundedRectangle(cornerRadius: Theme.Radius.small, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: Theme.Radius.small, style: .continuous)
                .strokeBorder(tone.foreground.opacity(0.28), lineWidth: 1)
        )
    }
}

/// Compact connection banner. Renders nothing when the computer is online or
/// idle, so a healthy connection takes no space.
struct ConnectionBanner: View {
    let status: LinkStatus
    var name: String = ""
    let reconnect: () -> Void

    var body: some View {
        switch status {
        case .online, .idle:
            EmptyView()
        case .connecting:
            InlineBanner(
                text: name.isEmpty ? "Connecting…" : "\(name): Connecting…",
                icon: "antenna.radiowaves.left.and.right",
                tone: .neutral
            )
        case .waitingForComputer:
            InlineBanner(
                text: "Waiting for \(name.isEmpty ? "the computer" : name) to come online",
                icon: "desktopcomputer",
                tone: .neutral
            )
        case let .offline(message):
            InlineBanner(
                text: name.isEmpty ? message : "\(name): \(message)",
                icon: "wifi.slash",
                tone: .warning,
                actionTitle: "Retry",
                action: reconnect
            )
        case .locked:
            InlineBanner(
                text: name.isEmpty ? "Face ID is needed to connect." : "Face ID is needed to connect to \(name).",
                icon: "faceid",
                tone: .info,
                actionTitle: "Connect",
                action: reconnect
            )
        }
    }
}

/// The old status row, kept as a compact banner without an online row.
struct StatusRow: View {
    let status: LinkStatus
    var name: String = ""
    let reconnect: () -> Void

    var body: some View {
        ConnectionBanner(status: status, name: name, reconnect: reconnect)
    }
}
