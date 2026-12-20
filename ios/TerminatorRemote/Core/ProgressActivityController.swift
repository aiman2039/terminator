import ActivityKit
import Foundation

/// Starts, updates and ends the Lock Screen progress Live Activity from the
/// app only (no ActivityKit push: those payloads are not end-to-end
/// encrypted). Off by default; shows counts, never text.
@MainActor
final class ProgressActivityController {
    static let shared = ProgressActivityController()
    static let enabledKey = "progressLiveActivity"
    /// The counts freeze when the app leaves the foreground; after this the
    /// Lock Screen marks them as stale.
    static let staleAfter: TimeInterval = 15 * 60
    /// Refresh the stale date well before it passes, even without changes.
    static let refreshAfter: TimeInterval = 5 * 60

    private var activity: Activity<ProgressActivityAttributes>?
    private var lastState: ProgressActivityAttributes.ContentState?
    private var lastUpdate: Date?
    /// The user removed the activity during this run of work: no new one
    /// until working drops to zero and starts again.
    private var dismissedThisRun = false

    private init() {
        activity = Activity<ProgressActivityAttributes>.activities.first { Self.isShown($0.activityState) }
        lastState = activity?.content.state
    }

    /// Active, or past its stale date but still on the Lock Screen.
    nonisolated static func isShown(_ state: ActivityState) -> Bool {
        state == .active || state == .stale
    }

    /// Call with fresh counts while the app is active.
    func sync(_ counts: NowCounts, enabled: Bool) {
        guard enabled, ActivityAuthorizationInfo().areActivitiesEnabled else {
            dismissedThisRun = false
            endAll()
            return
        }
        // Connecting computers report zero; wait instead of ending early.
        // Offline ones do not hold this (see `NowModel.holdsCounts`).
        guard counts.settled else { return }
        guard counts.working > 0 else {
            dismissedThisRun = false
            endAll()
            return
        }
        if let current = activity, current.activityState == .dismissed {
            activity = nil
            lastState = nil
            lastUpdate = nil
            dismissedThisRun = true
        }
        guard !dismissedThisRun else { return }
        let state = ProgressActivityAttributes.ContentState(
            working: counts.working,
            needsYou: counts.needsYou,
            swarmDone: counts.swarmDone,
            swarmTotal: counts.swarmTotal
        )
        let content = ActivityContent(state: state, staleDate: Date().addingTimeInterval(Self.staleAfter))
        if activity.map({ !Self.isShown($0.activityState) }) ?? true {
            // Adopt one still shown (for example after a relaunch) instead of adding another.
            activity = Activity<ProgressActivityAttributes>.activities.first { Self.isShown($0.activityState) }
            lastState = activity?.content.state
            lastUpdate = nil
        }
        if let current = activity {
            let stale = current.activityState == .stale
            let due = stale || lastUpdate.map { Date().timeIntervalSince($0) >= Self.refreshAfter } ?? true
            guard state != lastState || due else { return }
            lastState = state
            lastUpdate = Date()
            endOthers(keeping: current.id)
            Task { await current.update(content) }
            return
        }
        endOthers(keeping: nil)
        do {
            activity = try Activity.request(
                attributes: ProgressActivityAttributes(),
                content: content,
                pushType: nil
            )
            lastState = state
            lastUpdate = Date()
        } catch {
            activity = nil
        }
    }

    func endAll() {
        activity = nil
        lastState = nil
        lastUpdate = nil
        endOthers(keeping: nil)
    }

    /// Ends every progress activity except `id`, so at most one is shown.
    private func endOthers(keeping id: String?) {
        for other in Activity<ProgressActivityAttributes>.activities where other.id != id {
            Task { await other.end(nil, dismissalPolicy: .immediate) }
        }
    }
}
