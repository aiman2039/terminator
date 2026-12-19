import Foundation
import Testing
@testable import TerminatorRemote

private func decodedSession(
    kind: String = "agent",
    agent: String? = "claude",
    agentState: String? = nil
) throws -> SessionInfo {
    var object: [String: Any] = [
        "id": "s1",
        "project": "web",
        "label": "agent",
        "kind": kind,
        "live": true,
        "rows": 24,
        "cols": 80,
        "desktop_attached": false,
        "chat": true,
    ]
    if let agent { object["agent"] = agent }
    if let agentState { object["agent_state"] = agentState }
    let data = try JSONSerialization.data(withJSONObject: object)
    return try JSONDecoder().decode(SessionInfo.self, from: data)
}

struct TerminalKeyAccessibilityTests {
    @Test func everyKeyHasAnExplicitSpokenName() {
        #expect(BarKey.control.accessibilityLabel == "Control")
        #expect(BarKey.up.accessibilityLabel == "Arrow up")
        #expect(BarKey.down.accessibilityLabel == "Arrow down")
        #expect(BarKey.left.accessibilityLabel == "Arrow left")
        #expect(BarKey.right.accessibilityLabel == "Arrow right")
        #expect(BarKey.escape.accessibilityLabel == "Escape")
        #expect(BarKey.interrupt.accessibilityLabel == "Interrupt")
        #expect(BarKey.control.accessibilityHint.contains("Control"))
        for key in BarKey.allCases {
            #expect(!key.accessibilityLabel.isEmpty)
            #expect(key.accessibilityLabel != "^")
            #expect(key.accessibilityLabel != key.rawValue || key.rawValue.count > 1)
        }
    }
}

struct SessionStatePresentationTests {
    @Test func everyAgentStateHasItsOwnToneAndIcon() throws {
        let failed = SessionStatePresentation.badge(for: try decodedSession(agentState: "failed"))
        #expect(failed == SessionBadge(text: "Failed", icon: "xmark.octagon.fill", tone: .danger))

        let running = SessionStatePresentation.badge(for: try decodedSession(agentState: "running"))
        #expect(running == SessionBadge(text: "Working", icon: "play.fill", tone: .info))

        let completed = SessionStatePresentation.badge(for: try decodedSession(agentState: "completed"))
        #expect(completed == SessionBadge(text: "Done", icon: "checkmark.circle.fill", tone: .success))

        let waitingPermission = SessionStatePresentation.badge(for: try decodedSession(agentState: "waiting_permission"))
        #expect(waitingPermission == SessionBadge(text: "Needs permission", icon: "hand.raised.fill", tone: .warning))

        let waitingInput = SessionStatePresentation.badge(for: try decodedSession(agentState: "waiting_input"))
        #expect(waitingInput == SessionBadge(text: "Needs input", icon: "keyboard", tone: .warning))

        let stopped = SessionStatePresentation.badge(for: try decodedSession(agentState: "stopped"))
        #expect(stopped == SessionBadge(text: "Stopped", icon: "pause.circle.fill", tone: .neutral))

        let live = SessionStatePresentation.badge(for: try decodedSession(agentState: nil))
        #expect(live == SessionBadge(text: "Live", icon: "play.fill", tone: .success))

        let viewOnly = SessionStatePresentation.badge(for: try decodedSession(kind: "editor", agent: nil, agentState: nil))
        #expect(viewOnly == SessionBadge(text: "View only", icon: "eye", tone: .neutral))
    }

    @Test func waitingUsesTheSameRuleAtTheProjectRoot() throws {
        #expect(SessionStatePresentation.isWaiting(try decodedSession(agentState: "waiting_input")))
        #expect(SessionStatePresentation.isWaiting(try decodedSession(agentState: "waiting_permission")))
        #expect(!SessionStatePresentation.isWaiting(try decodedSession(agentState: "failed")))
        #expect(!SessionStatePresentation.isWaiting(try decodedSession(agentState: "running")))
        #expect(!SessionStatePresentation.isWaiting(try decodedSession(agentState: nil)))
    }
}
