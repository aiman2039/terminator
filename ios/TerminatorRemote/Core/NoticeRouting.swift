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

    func canAnswer(_ notice: Notice) -> Bool {
        PermissionGate.offers(notice, capabilities: capabilities)
    }
}

extension HostClient {
    var noticeSnapshot: NoticeHostSnapshot {
        NoticeHostSnapshot(id: id, notices: notices, capabilities: capabilities)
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

/// A notification tap destination inside the Inbox navigation stack.
struct NoticeRoute: Identifiable, Hashable {
    let hostId: String
    let noticeId: String

    var id: String { hostId + "/" + noticeId }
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

    /// Notices that offer Allow once / Deny on this iPhone now.
    static func answerableCount(hosts: [NoticeHostSnapshot]) -> Int {
        hosts.reduce(0) { total, host in
            total + host.notices.filter(host.canAnswer).count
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
