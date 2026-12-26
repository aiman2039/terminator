import ActivityKit
import SwiftUI
import WidgetKit

@main
struct TerminatorRemoteWidgets: WidgetBundle {
    var body: some Widget {
        ProgressLiveActivity()
    }
}

/// Lock Screen and Dynamic Island presentation of the progress counts.
/// Every count has an icon and a word, so state never depends on color.
struct ProgressLiveActivity: Widget {
    var body: some WidgetConfiguration {
        ActivityConfiguration(for: ProgressActivityAttributes.self) { context in
            ProgressLockScreenView(state: context.state, stale: context.isStale)
                .activityBackgroundTint(nil)
        } dynamicIsland: { context in
            DynamicIsland {
                DynamicIslandExpandedRegion(.leading) {
                    CountLabel(icon: "play.circle.fill", word: "Working", count: context.state.working, tint: .blue)
                }
                DynamicIslandExpandedRegion(.trailing) {
                    CountLabel(icon: "hand.raised.fill", word: "Needs you", count: context.state.needsYou, tint: .orange)
                }
                DynamicIslandExpandedRegion(.bottom) {
                    if context.isStale {
                        Label("Open Terminator Remote to refresh", systemImage: "clock.arrow.circlepath")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    } else if context.state.swarmTotal > 0 {
                        SwarmLine(state: context.state)
                    }
                }
            } compactLeading: {
                HStack(spacing: 3) {
                    Image(systemName: "play.circle.fill").foregroundStyle(.blue)
                    Text("\(context.state.working)")
                }
                .accessibilityElement(children: .ignore)
                .accessibilityLabel("Working \(context.state.working)")
            } compactTrailing: {
                HStack(spacing: 3) {
                    Image(systemName: "hand.raised.fill").foregroundStyle(.orange)
                    Text("\(context.state.needsYou)")
                }
                .accessibilityElement(children: .ignore)
                .accessibilityLabel("Needs you \(context.state.needsYou)")
            } minimal: {
                if context.state.needsYou > 0 {
                    Image(systemName: "hand.raised.fill")
                        .foregroundStyle(.orange)
                        .accessibilityLabel("Needs you \(context.state.needsYou)")
                } else {
                    Image(systemName: "play.circle.fill")
                        .foregroundStyle(.blue)
                        .accessibilityLabel("Working \(context.state.working)")
                }
            }
        }
    }
}

private struct ProgressLockScreenView: View {
    let state: ProgressActivityAttributes.ContentState
    let stale: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 16) {
                CountLabel(icon: "play.circle.fill", word: "Working", count: state.working, tint: .blue)
                CountLabel(icon: "hand.raised.fill", word: "Needs you", count: state.needsYou, tint: .orange)
                Spacer(minLength: 0)
            }
            if !stale && state.swarmTotal > 0 {
                SwarmLine(state: state)
            }
            if stale {
                Label("Open Terminator Remote to refresh", systemImage: "clock.arrow.circlepath")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
        }
        .padding(16)
    }
}

private struct CountLabel: View {
    let icon: String
    let word: String
    let count: Int
    let tint: Color

    var body: some View {
        HStack(spacing: 6) {
            Image(systemName: icon)
                .foregroundStyle(tint)
                .accessibilityHidden(true)
            Text("\(count)")
                .font(.title3.weight(.bold).monospacedDigit())
            Text(word)
                .font(.subheadline)
                .foregroundStyle(.secondary)
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("\(word) \(count)")
    }
}

private struct SwarmLine: View {
    let state: ProgressActivityAttributes.ContentState

    var body: some View {
        HStack(spacing: 8) {
            Image(systemName: "square.stack.3d.up.fill")
                .foregroundStyle(.green)
                .accessibilityHidden(true)
            Text("Swarm \(state.swarmDone)/\(state.swarmTotal)")
                .font(.subheadline.weight(.semibold).monospacedDigit())
            ProgressView(value: Double(state.swarmDone), total: Double(max(state.swarmTotal, 1)))
                .tint(.green)
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Swarm, done \(state.swarmDone) of \(state.swarmTotal)")
    }
}
