import SwiftUI

/// Semantic status tone. Every badge also carries an icon and words, so
/// status never depends on color alone.
enum Tone {
    case accent
    case success
    case warning
    case danger
    case info
    case neutral

    var foreground: Color {
        switch self {
        case .accent: return Theme.accent
        case .success: return Theme.success
        case .warning: return Theme.warning
        case .danger: return Theme.danger
        case .info: return Theme.info
        case .neutral: return Theme.textSecondary
        }
    }

    var background: Color {
        switch self {
        case .accent: return Theme.accentBackground
        case .success: return Theme.successBackground
        case .warning: return Theme.warningBackground
        case .danger: return Theme.dangerBackground
        case .info: return Theme.infoBackground
        case .neutral: return Theme.neutralBackground
        }
    }
}

/// A rounded surface card.
struct Card<Content: View>: View {
    var padding: CGFloat = 14
    @ViewBuilder var content: () -> Content

    var body: some View {
        content()
            .padding(padding)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Theme.surface, in: RoundedRectangle(cornerRadius: Theme.Radius.card, style: .continuous))
            .overlay(
                RoundedRectangle(cornerRadius: Theme.Radius.card, style: .continuous)
                    .strokeBorder(Theme.cardBorder, lineWidth: 1)
            )
    }
}

/// Icon + words badge with a semantic tone.
extension Tone {
    init(_ tone: SessionTone) {
        switch tone {
        case .success: self = .success
        case .warning: self = .warning
        case .danger: self = .danger
        case .info: self = .info
        case .neutral: self = .neutral
        }
    }
}

struct StatusBadge: View {
    let text: String
    var icon: String = "circle.fill"
    var tone: Tone = .neutral

    var body: some View {
        HStack(spacing: 4) {
            Image(systemName: icon)
                .font(.caption.weight(.semibold))
                .accessibilityHidden(true)
            Text(text)
                .font(.caption.weight(.semibold))
                .lineLimit(3)
                .multilineTextAlignment(.leading)
        }
        .foregroundStyle(tone.foreground)
        .padding(.horizontal, 8)
        .padding(.vertical, 4)
        .background(tone.background, in: Capsule())
        .accessibilityElement(children: .combine)
        .accessibilityLabel(text)
    }
}

struct SectionHeader: View {
    let title: String
    var count: Int? = nil

    var body: some View {
        HStack(spacing: 6) {
            Text(title)
                .font(.footnote.weight(.semibold))
                .foregroundStyle(Theme.textSecondary)
                .textCase(.uppercase)
                .tracking(0.6)
            if let count {
                Text("\(count)")
                    .font(.caption.weight(.medium))
                    .foregroundStyle(Theme.textSecondary)
                    .padding(.horizontal, 6)
                    .padding(.vertical, 1)
                    .background(Theme.surfaceSecondary, in: Capsule())
            }
            Spacer()
        }
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isHeader)
    }
}

/// 44 pt minimum target for icon-only and compact controls.
struct IconButton: View {
    let systemName: String
    let label: String
    var role: ButtonRole? = nil
    var tint: Color = Theme.accent
    let action: () -> Void

    var body: some View {
        Button(role: role, action: action) {
            Image(systemName: systemName)
                .font(.body.weight(.semibold))
                .foregroundStyle(role == .destructive ? Theme.danger : tint)
                .frame(minWidth: Theme.tapTarget, minHeight: Theme.tapTarget)
                .contentShape(Rectangle())
        }
        .buttonStyle(PressableButtonStyle())
        .accessibilityLabel(label)
    }
}

// MARK: Button styles

/// Gives plain buttons a visible pressed state without changing their layout.
struct PressableButtonStyle: ButtonStyle {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .opacity(configuration.isPressed ? 0.55 : 1)
            .scaleEffect(reduceMotion ? 1 : (configuration.isPressed ? 0.98 : 1))
            .animation(Theme.animation(reduceMotion), value: configuration.isPressed)
    }
}

struct PrimaryButtonStyle: ButtonStyle {
    var fullWidth = false
    @Environment(\.isEnabled) private var isEnabled

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.headline)
            .foregroundStyle(Color.white)
            .padding(.horizontal, 16)
            .padding(.vertical, 10)
            .frame(maxWidth: fullWidth ? .infinity : nil, minHeight: Theme.tapTarget)
            .background(
                (isEnabled ? Theme.accent : Theme.textTertiary)
                    .opacity(configuration.isPressed ? 0.8 : 1),
                in: RoundedRectangle(cornerRadius: Theme.Radius.button, style: .continuous)
            )
            .opacity(isEnabled ? (configuration.isPressed ? 0.8 : 1) : 0.65)
            .scaleEffect(configuration.isPressed ? 0.985 : 1)
            .contentShape(Rectangle())
    }
}

struct SecondaryButtonStyle: ButtonStyle {
    var fullWidth = false
    @Environment(\.isEnabled) private var isEnabled

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.headline)
            .foregroundStyle(Theme.accent)
            .padding(.horizontal, 16)
            .padding(.vertical, 10)
            .frame(maxWidth: fullWidth ? .infinity : nil, minHeight: Theme.tapTarget)
            .background(
                Theme.surface.opacity(configuration.isPressed ? 0.7 : 1),
                in: RoundedRectangle(cornerRadius: Theme.Radius.button, style: .continuous)
            )
            .overlay(
                RoundedRectangle(cornerRadius: Theme.Radius.button, style: .continuous)
                    .strokeBorder(Theme.separator, lineWidth: 1)
            )
            .opacity(isEnabled ? (configuration.isPressed ? 0.75 : 1) : 0.55)
            .scaleEffect(configuration.isPressed ? 0.985 : 1)
            .contentShape(Rectangle())
    }
}

struct DestructiveButtonStyle: ButtonStyle {
    var fullWidth = false
    @Environment(\.isEnabled) private var isEnabled

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.headline)
            .foregroundStyle(Theme.danger)
            .padding(.horizontal, 16)
            .padding(.vertical, 10)
            .frame(maxWidth: fullWidth ? .infinity : nil, minHeight: Theme.tapTarget)
            .background(
                Theme.dangerBackground,
                in: RoundedRectangle(cornerRadius: Theme.Radius.button, style: .continuous)
            )
            .opacity(isEnabled ? (configuration.isPressed ? 0.75 : 1) : 0.55)
            .scaleEffect(configuration.isPressed ? 0.985 : 1)
            .contentShape(Rectangle())
    }
}

extension View {
    /// Ensures a control has at least a 44 pt touch target.
    func tapTarget() -> some View {
        frame(minWidth: Theme.tapTarget, minHeight: Theme.tapTarget)
            .contentShape(Rectangle())
    }
}

/// A permission prompt in a session: the request, then Deny and Allow once
/// right here, each behind its own Face ID. Details opens the full screen.
/// The prompt is captured when it appears; a newer prompt replaces the card,
/// and an answer is sent only while the captured prompt is still current.
struct PermissionBanner: View {
    @ObservedObject var host: HostClient
    let sessionId: String
    @State private var sending = false
    @State private var outcome: PermissionOutcome?
    @State private var answered: (id: String, seq: UInt64)?
    @State private var haptic = 0
    @State private var hapticOK = true
    @Environment(\.dynamicTypeSize) private var typeSize

    /// At accessibility text sizes the full request would push the terminal
    /// off screen, so the summary is clipped there and Allow moves to Details.
    private var inlineAllow: Bool { !typeSize.isAccessibilitySize }

    private var prompt: Notice? {
        guard let notice = host.permissionPrompt(session: sessionId) else { return nil }
        if let answered, answered.id == notice.id, answered.seq == notice.permission?.eventSeq {
            return nil
        }
        return notice
    }

    private var promptKey: String {
        guard let notice = host.permissionPrompt(session: sessionId) else { return "" }
        return "\(notice.id)-\(notice.permission?.eventSeq ?? 0)"
    }

    var body: some View {
        Group {
            if let prompt {
                card(prompt)
            } else if case let .done(text) = outcome {
                Label(text, systemImage: "checkmark.circle.fill")
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(Theme.success)
                    .frame(maxWidth: .infinity, minHeight: Theme.tapTarget)
                    .background(Theme.successBackground)
                    .task {
                        try? await Task.sleep(for: .seconds(1.5))
                        outcome = nil
                    }
            }
        }
        .sensoryFeedback(trigger: haptic) { _, _ in hapticOK ? .success : .warning }
        .onChange(of: promptKey) { _, _ in
            // A new prompt never shows the last one's error.
            if case .done = outcome { return }
            outcome = nil
        }
    }

    private func card(_ prompt: Notice) -> some View {
        let summary = prompt.permission?.summary ?? ""
        let truncated = prompt.permission?.truncated ?? false
        let tool = prompt.permission?.tool ?? ""
        return VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 8) {
                Image(systemName: "hand.raised.fill")
                    .foregroundStyle(Theme.warning)
                    .accessibilityHidden(true)
                Text(AgentName.title(prompt))
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(Theme.textPrimary)
                    .lineLimit(2)
                Spacer(minLength: 4)
                NavigationLink {
                    PermissionView(notice: prompt, offersChat: false).environmentObject(host)
                } label: {
                    Text("Details")
                        .font(.subheadline.weight(.semibold))
                        .frame(minHeight: Theme.tapTarget)
                }
                .accessibilityHint("Opens the full request.")
            }
            if !summary.isEmpty || !tool.isEmpty {
                VStack(alignment: .leading, spacing: 4) {
                    if !tool.isEmpty {
                        Text(tool)
                            .font(.caption.weight(.semibold))
                            .foregroundStyle(Theme.textSecondary)
                    }
                    if !summary.isEmpty {
                        // Allow is offered here only next to the whole request:
                        // never clip it, or the end of a command could hide.
                        Text(summary)
                            .font(.themeMono(.footnote))
                            .foregroundStyle(Theme.textPrimary)
                            .lineLimit(inlineAllow ? nil : 3)
                            .fixedSize(horizontal: false, vertical: inlineAllow)
                    }
                }
                .padding(8)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(Theme.surface, in: RoundedRectangle(cornerRadius: Theme.Radius.small))
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(tool.isEmpty ? summary : "\(tool): \(summary)")
            }
            if truncated && !host.offersDetails(prompt) {
                Text(PermissionPrompt.hiddenDetailsText)
                    .font(.caption)
                    .foregroundStyle(Theme.textSecondary)
            } else if truncated || !inlineAllow {
                Text("Open Details to read the full request and allow it.")
                    .font(.caption)
                    .foregroundStyle(Theme.textSecondary)
            }
            if case let .failed(text) = outcome {
                Text(text)
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(Theme.danger)
            } else if outcome == .closed {
                Text(PermissionOutcome.closedText)
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(Theme.textSecondary)
            }
            HStack(spacing: 10) {
                Button { send(.deny, prompt) } label: {
                    Label("Deny", systemImage: "xmark").frame(maxWidth: .infinity)
                }
                .buttonStyle(DestructiveButtonStyle(fullWidth: true))
                .accessibilityHint("Presses Esc on the computer. Face ID is required.")
                if inlineAllow {
                    Button { send(.allowOnce, prompt) } label: {
                        if sending {
                            ProgressView().tint(.white).frame(maxWidth: .infinity)
                        } else {
                            Label("Allow once", systemImage: "faceid").frame(maxWidth: .infinity)
                        }
                    }
                    .buttonStyle(PrimaryButtonStyle(fullWidth: true))
                    .disabled(truncated)
                    .accessibilityHint("Presses the allow-once key on the computer. Face ID is required.")
                }
            }
            .disabled(sending)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 10)
        .background(Theme.warningBackground)
        .overlay(alignment: .bottom) {
            Rectangle().fill(Theme.warning.opacity(0.25)).frame(height: 1)
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel("\(AgentName.title(prompt)). Needs your answer.")
    }

    private func send(_ choice: PermissionChoice, _ target: Notice) {
        guard !sending else { return }
        guard let live = host.permissionPrompt(session: sessionId),
              live.id == target.id, target.permission?.isSame(as: live.permission) == true
        else {
            outcome = .closed
            Announce.say(PermissionOutcome.closedText)
            return
        }
        sending = true
        outcome = nil
        Task {
            do {
                try await host.answer(target, choice)
                answered = (target.id, target.permission?.eventSeq ?? 0)
                outcome = .done(choice.doneText)
                hapticOK = choice == .allowOnce
                haptic += 1
                Announce.say(choice.doneText)
            } catch PermissionAuthError.cancelled {
                // Face ID cancelled: nothing was sent, keep the card.
            } catch {
                outcome = PermissionOutcome.from(error: error)
                hapticOK = false
                haptic += 1
                if case let .failed(text) = outcome { Announce.say(text) }
            }
            sending = false
        }
    }
}

struct DetailRow: View {
    let label: String
    let value: String

    var body: some View {
        ViewThatFits(in: .horizontal) {
            HStack(alignment: .firstTextBaseline, spacing: 12) {
                Text(label)
                    .font(.subheadline)
                    .foregroundStyle(Theme.textSecondary)
                Spacer(minLength: 8)
                Text(value)
                    .font(.subheadline)
                    .foregroundStyle(Theme.textPrimary)
                    .multilineTextAlignment(.trailing)
                    .fixedSize(horizontal: false, vertical: true)
            }
            VStack(alignment: .leading, spacing: 2) {
                Text(label)
                    .font(.subheadline)
                    .foregroundStyle(Theme.textSecondary)
                Text(value)
                    .font(.subheadline)
                    .foregroundStyle(Theme.textPrimary)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .accessibilityElement(children: .combine)
        .accessibilityLabel("\(label): \(value)")
    }
}
