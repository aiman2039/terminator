import SwiftUI

/// Plain display words, tones and icons for raw Swarm state strings.
enum SwarmStateText {
    static func task(_ state: String) -> String {
        switch state {
        case "ready": return "Ready"
        case "claimed": return "Working"
        case "blocked": return "Blocked"
        case "done": return "Done"
        case "failed": return "Failed"
        default: return state.capitalized
        }
    }

    static func board(_ status: String) -> String {
        switch status {
        case "running": return "Running"
        case "stopped": return "Stopped"
        case "stopped (runner gone)": return "Stopped unexpectedly"
        default: return status.capitalized
        }
    }

    static func tone(_ state: String) -> Tone {
        switch state {
        case "done": return .success
        case "failed": return .danger
        case "blocked": return .warning
        case "claimed": return .info
        default: return .neutral
        }
    }

    static func icon(_ state: String) -> String {
        switch state {
        case "ready": return "tray"
        case "claimed": return "hammer"
        case "blocked": return "pause.circle"
        case "done": return "checkmark.circle"
        case "failed": return "xmark.octagon"
        default: return "circle"
        }
    }
}

/// Simple capsule progress bar: "Done n of total".
struct SwarmProgressBar: View {
    let done: Int
    let total: Int

    private var fraction: CGFloat {
        guard total > 0 else { return 0 }
        return min(1, max(0, CGFloat(done) / CGFloat(total)))
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text("Done \(done) of \(total)")
                .font(.caption.weight(.semibold))
                .foregroundStyle(Theme.textSecondary)
            GeometryReader { proxy in
                ZStack(alignment: .leading) {
                    Capsule().fill(Theme.surfaceSecondary)
                    Capsule()
                        .fill(Theme.success)
                        .frame(width: proxy.size.width * fraction)
                }
            }
            .frame(height: 8)
            .overlay(Capsule().strokeBorder(Theme.cardBorder, lineWidth: 1))
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Progress")
        .accessibilityValue("Done \(done) of \(total)")
    }
}

/// One filter chip with an icon, a word and a count. Filled when selected.
struct SwarmFilterChip: View {
    let title: String
    let icon: String
    let count: Int
    let selected: Bool
    var tone: Tone = .accent
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 6) {
                Image(systemName: icon)
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(selected ? Color.white : tone.foreground)
                    .accessibilityHidden(true)
                Text(title)
                    .font(.subheadline.weight(.semibold))
                Text("\(count)")
                    .font(.caption.weight(.bold))
                    .padding(.horizontal, 6)
                    .padding(.vertical, 1)
                    .background(
                        selected ? Color.white.opacity(0.25) : Theme.surfaceSecondary,
                        in: Capsule()
                    )
            }
            .foregroundStyle(selected ? Color.white : Theme.textPrimary)
            .padding(.horizontal, 12)
            .frame(minHeight: Theme.tapTarget)
            .background(
                Capsule().fill(selected ? Theme.accent : Theme.surface)
            )
            .overlay(
                Capsule().strokeBorder(selected ? Color.clear : Theme.separator, lineWidth: 1)
            )
            .contentShape(Capsule())
        }
        .buttonStyle(PressableButtonStyle())
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(title)
        .accessibilityValue("\(count) task\(count == 1 ? "" : "s")")
        .accessibilityAddTraits(selected ? [.isButton, .isSelected] : .isButton)
    }
}

/// A waiting owner decision: the question, then Approve (sends the
/// recommendation), one button per other option, and Revise for a free-text
/// answer. Every answer goes through `swarm_decide` and closes the decision.
struct SwarmDecisionCallout: View {
    let task: SwarmTask
    let canControl: Bool
    let busy: Bool
    @Binding var draft: String
    let send: (String) -> Void

    @State private var revising = false
    @State private var pending: String?

    private var hasChoices: Bool { task.recommendation != nil || !task.options.isEmpty }
    private var trimmedDraft: String { draft.trimmingCharacters(in: .whitespacesAndNewlines) }
    private var otherOptions: [String] { task.options.filter { $0 != task.recommendation } }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Label("Decision needed", systemImage: "exclamationmark.bubble.fill")
                .font(.headline)
                .foregroundStyle(Theme.warning)
            Text(task.blockReason ?? task.brief)
                .font(.body)
                .foregroundStyle(Theme.textPrimary)
                .fixedSize(horizontal: false, vertical: true)
            if let rec = task.recommendation {
                VStack(alignment: .leading, spacing: 2) {
                    Text("Recommended")
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(Theme.textSecondary)
                    Text(rec)
                        .font(.subheadline)
                        .foregroundStyle(Theme.textPrimary)
                        .fixedSize(horizontal: false, vertical: true)
                }
                .accessibilityElement(children: .combine)
            }
            if canControl {
                controls
            }
        }
        .padding(14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Theme.warningBackground, in: RoundedRectangle(cornerRadius: Theme.Radius.card, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: Theme.Radius.card, style: .continuous)
                .strokeBorder(Theme.warning.opacity(0.35), lineWidth: 1)
        )
        .confirmationDialog(
            "Send this answer?",
            isPresented: Binding(get: { pending != nil }, set: { if !$0 { pending = nil } }),
            titleVisibility: .visible,
            presenting: pending
        ) { answer in
            Button("Send") { send(answer) }
            Button("Cancel", role: .cancel) {}
        } message: { answer in
            Text("“\(answer)” goes to the swarm and closes this decision.")
        }
    }

    @ViewBuilder
    private var controls: some View {
        if let rec = task.recommendation {
            Button { pending = rec } label: {
                Label("Approve", systemImage: "checkmark.circle.fill")
            }
            .buttonStyle(PrimaryButtonStyle(fullWidth: true))
            .disabled(busy)
            .accessibilityHint("Answers with the recommendation.")
        }
        ForEach(otherOptions, id: \.self) { option in
            Button { pending = option } label: {
                Text(option)
                    .multilineTextAlignment(.center)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .buttonStyle(SecondaryButtonStyle(fullWidth: true))
            .disabled(busy)
            .accessibilityLabel("Answer \(option)")
        }
        if hasChoices && !revising {
            Button { revising = true } label: {
                Label("Revise…", systemImage: "square.and.pencil")
            }
            .buttonStyle(SecondaryButtonStyle(fullWidth: true))
            .disabled(busy)
            .accessibilityHint("Write your own answer.")
        } else {
            TextField("Type your answer…", text: $draft, axis: .vertical)
                .lineLimit(1...6)
                .padding(10)
                .background(Theme.surface, in: RoundedRectangle(cornerRadius: Theme.Radius.small, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: Theme.Radius.small, style: .continuous)
                        .strokeBorder(Theme.separator, lineWidth: 1)
                )
                .accessibilityLabel("Your answer")
            Text("Your answer goes to the swarm and closes this decision.")
                .font(.caption)
                .foregroundStyle(Theme.textSecondary)
            Button { send(trimmedDraft) } label: {
                Label("Send answer", systemImage: "paperplane.fill")
            }
            .buttonStyle(PrimaryButtonStyle(fullWidth: true))
            .disabled(busy || trimmedDraft.isEmpty)
        }
    }
}
