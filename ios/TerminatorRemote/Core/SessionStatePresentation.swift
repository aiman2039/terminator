import Foundation

/// Tone of a session state badge, mapped by the UI to its semantic colors.
enum SessionTone: Equatable {
    case success
    case warning
    case danger
    case info
    case neutral
}

/// Words, icon and tone for one session card badge. Never color-only.
struct SessionBadge: Equatable {
    let text: String
    let icon: String
    let tone: SessionTone
}

/// Maps every agent state to its own badge instead of one green "active" look.
enum SessionStatePresentation {
    static func isWaiting(_ session: SessionInfo) -> Bool {
        session.agentState?.contains("waiting") == true
    }

    static func badge(for session: SessionInfo) -> SessionBadge {
        if session.viewOnly {
            return SessionBadge(text: "View only", icon: "eye", tone: .neutral)
        }
        guard let state = session.agentState else {
            return SessionBadge(text: "Live", icon: "play.fill", tone: .success)
        }
        let text = NoticeStateText.text(state)
        if state.contains("waiting") {
            return SessionBadge(text: text, icon: NoticeStateText.icon(state), tone: .warning)
        }
        switch state {
        case "running":
            return SessionBadge(text: text, icon: "play.fill", tone: .info)
        case "completed", "done":
            return SessionBadge(text: text, icon: "checkmark.circle.fill", tone: .success)
        case "failed":
            return SessionBadge(text: text, icon: "xmark.octagon.fill", tone: .danger)
        case "stopped", "interrupted":
            return SessionBadge(text: text, icon: "pause.circle.fill", tone: .neutral)
        default:
            return SessionBadge(text: text, icon: "bell.fill", tone: .neutral)
        }
    }
}

extension SessionInfo {
    /// The same session with a newer agent state (from its open chat).
    func withAgentState(_ state: String?) -> SessionInfo {
        SessionInfo(
            id: id, project: project, label: label, kind: kind, agent: agent,
            agentState: state, live: live, rows: rows, cols: cols,
            desktopAttached: desktopAttached, chat: chat, controller: controller,
            activity: activity, updatedAt: updatedAt
        )
    }
}
