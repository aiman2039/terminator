import ActivityKit
import Foundation

/// The Lock Screen progress Live Activity, shared by the app and the widget
/// extension. Counts only: never a project, agent or notice text. The app
/// starts, updates and ends it locally; there is no ActivityKit push,
/// because those payloads are not end-to-end encrypted.
struct ProgressActivityAttributes: ActivityAttributes {
    struct ContentState: Codable, Hashable {
        var working: Int
        var needsYou: Int
        /// Done and total tasks of running swarm boards; total 0 hides it.
        var swarmDone: Int
        var swarmTotal: Int

        /// "Working 3 · Needs you 1 · Swarm 4/7"
        var summary: String {
            var parts = ["Working \(working)", "Needs you \(needsYou)"]
            if swarmTotal > 0 { parts.append("Swarm \(swarmDone)/\(swarmTotal)") }
            return parts.joined(separator: " · ")
        }
    }
}
