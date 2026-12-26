import Foundation

/// The only two fields a notification tap may use to route: the computer
/// (`r`, room id) and the notice id. The visible alert title and body are
/// never read here, so opt-in notice text stays out of routing.
struct NoticeTap: Equatable {
    let hostId: String
    let noticeId: String

    init?(userInfo: [AnyHashable: Any]) {
        guard let host = (userInfo["r"] as? String)?.trimmingCharacters(in: .whitespacesAndNewlines),
              let notice = (userInfo["notice"] as? String)?.trimmingCharacters(in: .whitespacesAndNewlines),
              !host.isEmpty, !notice.isEmpty
        else { return nil }
        hostId = host
        noticeId = notice
    }

    init(hostId: String, noticeId: String) {
        self.hostId = hostId
        self.noticeId = noticeId
    }
}

/// A swarm board, or one task of it, opened from a notification tap.
struct SwarmRoute: Identifiable, Hashable {
    let hostId: String
    let board: String
    let task: String?

    var id: String { hostId + "/" + board + "/" + (task ?? "") }
}

/// A notification tap that opens a swarm board or task, or a terminal
/// session, instead of a notice. Routes by ids only (`r`, `kind`, `board`,
/// `task`, `session`); the alert title and body are never read.
enum PushTapRoute: Equatable {
    case swarm(SwarmRoute)
    case session(hostId: String, sessionId: String)

    init?(userInfo: [AnyHashable: Any]) {
        func field(_ key: String) -> String? {
            guard let value = (userInfo[key] as? String)?.trimmingCharacters(in: .whitespacesAndNewlines),
                  !value.isEmpty
            else { return nil }
            return value
        }
        guard let host = field("r") else { return nil }
        if let board = field("board") {
            self = .swarm(SwarmRoute(hostId: host, board: board, task: field("task")))
            return
        }
        // A finished turn opens its session; a session that needs you keeps
        // the notice route (permission or peek screen).
        if field("kind") == PushKind.turnFinished, let session = field("session") {
            self = .session(hostId: host, sessionId: session)
            return
        }
        return nil
    }
}

/// What a notification tap or an inbox row opens. The screen only; Face ID
/// still gates each permission answer and each terminal or chat open.
enum NoticeOpen: Equatable {
    case permission(hostId: String, noticeId: String)
    case peek(hostId: String, noticeId: String)
    case gone
}

/// The live state of one computer for notice routing (UI-free, testable).
struct NoticeHostSnapshot: Equatable {
    let id: String
    let notices: [Notice]
    let capabilities: Set<String>
    /// The sessions of `hosts_info`.
    var sessionIds: Set<String> = []

    func canAnswer(_ notice: Notice) -> Bool {
        PermissionGate.offers(notice, capabilities: capabilities)
    }
}

extension HostClient {
    var noticeSnapshot: NoticeHostSnapshot {
        NoticeHostSnapshot(
            id: id, notices: notices, capabilities: capabilities,
            sessionIds: Set(hostsInfo?.sessions.map(\.id) ?? [])
        )
    }
}

enum NoticeRouteResolver {
    /// Resolves by host and notice id only. An answerable prompt opens the
    /// permission screen; any other live notice opens the peek screen.
    static func resolve(hostId: String?, noticeId: String?, hosts: [NoticeHostSnapshot]) -> NoticeOpen {
        guard let hostId, let noticeId,
              let host = hosts.first(where: { $0.id == hostId }),
              let notice = host.notices.first(where: { $0.id == noticeId })
        else { return .gone }
        if host.canAnswer(notice) {
            return .permission(hostId: hostId, noticeId: noticeId)
        }
        return .peek(hostId: hostId, noticeId: noticeId)
    }

    static func resolve(tap: NoticeTap?, hosts: [NoticeHostSnapshot]) -> NoticeOpen {
        resolve(hostId: tap?.hostId, noticeId: tap?.noticeId, hosts: hosts)
    }
}

/// Where a notification tap, a link or Open chat goes. Ids only. Each tap has
/// its own `id`, so a second tap on the same notice opens it again.
struct TapTarget: Identifiable, Equatable {
    enum Kind: Equatable {
        case notice(String)
        case session(String)
        case swarm(SwarmRoute)
    }

    let id = UUID()
    let hostId: String
    let kind: Kind

    var opensNotice: Bool {
        if case .notice = kind { return true }
        return false
    }
}

/// What the iPhone offers for a notice.
enum NoticeRules {
    /// The agent waits for the user: an input or a permission.
    static func isWaiting(_ notice: Notice) -> Bool {
        notice.state.hasPrefix("waiting_")
    }

    /// The computer types a reply only while the agent waits for input.
    static func canReply(_ notice: Notice) -> Bool {
        notice.state == "waiting_input"
    }

    /// The session id of a notice. An older computer sends the session label
    /// in the same field: that is never an id.
    static func sessionId(_ notice: Notice, known: Set<String>) -> String? {
        notice.session.flatMap { known.contains($0) ? $0 : nil }
    }

    /// The waiting sessions that already show as a notice. An older computer
    /// gives no ids: its sessions count as shown only when every waiting one
    /// of the same agent, project and state has a notice, so none is hidden.
    static func covered(_ sessions: [SessionInfo], by notices: [Notice]) -> Set<String> {
        struct Group: Hashable {
            let agent: String
            let project: String
            let state: String
        }
        let known = Set(sessions.map(\.id))
        var covered: Set<String> = []
        var labels: [Group: Set<String>] = [:]
        for notice in notices where isWaiting(notice) {
            if let id = sessionId(notice, known: known) {
                covered.insert(id)
            } else if let label = notice.session, let project = notice.projectId {
                labels[Group(agent: notice.agent, project: project, state: notice.state), default: []]
                    .insert(label)
            }
        }
        guard !labels.isEmpty else { return covered }
        let open = sessions.filter { $0.live && !covered.contains($0.id) }
        for (group, names) in labels {
            let same = open.filter {
                $0.agent == group.agent && $0.project == group.project && $0.agentState == group.state
            }
            if same.count <= names.count { covered.formUnion(same.map(\.id)) }
        }
        return covered
    }

    /// The computer refuses a screen while its notice-text switch is off.
    static func isScreenTextOff(_ error: Error) -> Bool {
        if case RPCError.refused("unsupported") = error { return true }
        return false
    }
}

/// Derived inbox lists, built once per change instead of in every view body.
enum NoticeInbox {
    static func items(hosts: [NoticeHostSnapshot]) -> [InboxItem] {
        hosts.flatMap { host in
            host.notices.map { InboxItem(host: host.id, notice: $0) }
        }
        .sorted { left, right in
            let leftTime = left.notice.createdMs ?? 0
            let rightTime = right.notice.createdMs ?? 0
            if leftTime != rightTime { return leftTime > rightTime }
            if left.host != right.host { return left.host < right.host }
            return left.notice.id < right.notice.id
        }
    }

    /// The notices of "Needs you": every waiting agent, one per session (an
    /// answerable prompt first, else the newest). Answerable ones come first.
    /// A notice without a known session id counts by itself.
    static func needsYou(_ items: [InboxItem], hosts: [NoticeHostSnapshot]) -> [InboxItem] {
        let byId = Dictionary(hosts.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        func answerable(_ item: InboxItem) -> Bool { byId[item.host]?.canAnswer(item.notice) == true }
        let waiting = items.filter { NoticeRules.isWaiting($0.notice) }
        var sessions: Set<String> = []
        return (waiting.filter(answerable) + waiting.filter { !answerable($0) }).filter { item in
            guard let session = NoticeRules.sessionId(item.notice, known: byId[item.host]?.sessionIds ?? [])
            else { return true }
            return sessions.insert(item.host + "/" + session).inserted
        }
    }
}

/// Notice remove/rollback for optimistic Dismiss and Snooze.
enum NoticeList {
    static func removing(_ id: String, from notices: [Notice]) -> [Notice] {
        notices.filter { $0.id != id }
    }

    /// Restores a notice after a failed change at its old index when that
    /// index still exists, and never adds a duplicate of a live notice.
    static func restoring(_ notice: Notice, at index: Int?, to notices: [Notice]) -> [Notice] {
        guard !notices.contains(where: { $0.id == notice.id }) else { return notices }
        var result = notices
        let position = min(max(index ?? result.count, 0), result.count)
        result.insert(notice, at: position)
        return result
    }
}

/// Keeps dismissed notice ids out of a list that a stale response or event
/// still carries.
enum DismissedNotices {
    static func filter(_ notices: [Notice], dismissed: Set<String>) -> [Notice] {
        guard !dismissed.isEmpty else { return notices }
        return notices.filter { !dismissed.contains($0.id) }
    }
}

/// Plain words for an agent state badge. Never color-only.
enum NoticeStateText {
    static func text(_ state: String) -> String {
        switch state {
        case "waiting_permission": return "Needs permission"
        case "waiting_input": return "Needs input"
        case "running": return "Working"
        case "completed", "done": return "Done"
        case "failed": return "Failed"
        case "stopped": return "Stopped"
        case "interrupted": return "Interrupted"
        case "": return "Notice"
        default:
            let words = state.replacingOccurrences(of: "_", with: " ")
            return words.prefix(1).uppercased() + words.dropFirst()
        }
    }

    static func icon(_ state: String) -> String {
        switch state {
        case "waiting_permission": return "hand.raised.fill"
        case "waiting_input": return "keyboard"
        case "running": return "play.fill"
        case "completed", "done": return "checkmark.circle.fill"
        case "failed": return "xmark.octagon.fill"
        case "stopped", "interrupted": return "pause.circle.fill"
        default: return "bell.fill"
        }
    }
}
