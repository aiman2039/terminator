import Foundation

/// One Agents inbox notice as the daemon sends it in `notices` / `list`.
struct Notice: Decodable, Identifiable, Hashable {
    let id: String
    let agent: String
    let project: String
    /// The project id, for routing to review (only while terminal access is on).
    let projectId: String?
    let state: String
    let createdMs: Int64?
    /// Only present when notice text is opted in on the computer.
    let text: String?
    /// The one open permission prompt, when the computer lets this iPhone answer it.
    let permission: PermissionPrompt?
    /// The terminal session, only while terminal access is on (`remote-terminal-v1`).
    /// Older computers send its label here: use it as an id only when
    /// `hosts_info` has it (`NoticeRules.sessionId`).
    let session: String?

    var created: Date? {
        createdMs.map { Date(timeIntervalSince1970: TimeInterval($0) / 1000) }
    }

    init(
        id: String, agent: String, project: String, state: String, createdMs: Int64?, text: String?,
        permission: PermissionPrompt? = nil, session: String? = nil, projectId: String? = nil
    ) {
        self.id = id
        self.agent = agent
        self.project = project
        self.projectId = projectId
        self.state = state
        self.createdMs = createdMs
        self.text = text
        self.permission = permission
        self.session = session
    }

    private enum Keys: String, CodingKey {
        case id, agent, project, state, text, permission, session
        case projectId = "project_id"
        case createdMs = "created_ms"
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        if let number = try? c.decode(Int64.self, forKey: .id) {
            id = String(number)
        } else {
            id = try c.decode(String.self, forKey: .id)
        }
        agent = try c.decodeIfPresent(String.self, forKey: .agent) ?? "agent"
        project = try c.decodeIfPresent(String.self, forKey: .project) ?? ""
        projectId = try? c.decodeIfPresent(String.self, forKey: .projectId)
        state = try c.decodeIfPresent(String.self, forKey: .state) ?? ""
        // The daemon sends 0 when it has no time.
        createdMs = try c.decodeIfPresent(Int64.self, forKey: .createdMs).flatMap { $0 > 0 ? $0 : nil }
        text = try c.decodeIfPresent(String.self, forKey: .text).flatMap { $0.isEmpty ? nil : $0 }
        permission = try? c.decodeIfPresent(PermissionPrompt.self, forKey: .permission)
        session = try? c.decodeIfPresent(String.self, forKey: .session)
    }
}

/// A permission prompt from the agent's own hook input (never terminal text).
struct PermissionPrompt: Decodable, Hashable {
    let tool: String
    let summary: String
    /// The hook event that opened the prompt; Allow and Deny send it back.
    let eventSeq: UInt64
    /// The tool name or command summary was cut at its display limit.
    let truncated: Bool
    /// The computer can send the full request (`permission-details-v1`).
    let details: Bool

    /// Shown while Allow is off because the request is not shown in full.
    static let hiddenDetailsText = "Cannot show all details. Answer on the computer."

    private enum Keys: String, CodingKey {
        case tool, summary, truncated, details
        case eventSeq = "event_seq"
    }

    init(tool: String, summary: String, eventSeq: UInt64, truncated: Bool = false, details: Bool = false) {
        self.tool = tool
        self.summary = summary
        self.eventSeq = eventSeq
        self.truncated = truncated
        self.details = details
    }

    /// The same request. `details` can go away while the prompt stays open.
    func isSame(as other: PermissionPrompt?) -> Bool {
        guard let other else { return false }
        return eventSeq == other.eventSeq && tool == other.tool
            && summary == other.summary && truncated == other.truncated
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        tool = try c.decodeIfPresent(String.self, forKey: .tool) ?? ""
        summary = try c.decodeIfPresent(String.self, forKey: .summary) ?? ""
        eventSeq = try c.decode(UInt64.self, forKey: .eventSeq)
        truncated = try c.decodeIfPresent(Bool.self, forKey: .truncated) ?? false
        details = try c.decodeIfPresent(Bool.self, forKey: .details) ?? false
    }
}

/// Capabilities the computer sends with its notices.
enum Capability {
    /// The computer answers Allow once / Deny with one key and never Enter.
    /// v2 requires a fresh Face ID signature bound to the room, session `h`,
    /// notice and hook event; the unsigned v1 answer is never offered.
    static let permissionReply = "permission-reply-v2"
    /// The computer sends the full request, and takes an Allow that signs it.
    static let permissionDetails = "permission-details-v1"
    /// Old unsigned capability, kept only to prove it is not offered.
    static let legacyPermissionReply = "permission-reply-v1"
    /// The computer answers the lightweight `ping` heartbeat op.
    static let relayPing = "relay-ping-v1"
}

/// Plain names for the permission screen.
enum AgentName {
    static func display(_ agent: String) -> String {
        switch agent {
        case "claude": return "Claude Code"
        case "codex": return "Codex"
        case "connor": return "Connor"
        case "cursor": return "Cursor"
        case "grok": return "Grok"
        case "opencode": return "OpenCode"
        case "muse": return "Muse Code"
        case "pi": return "Pi"
        case "gemini": return "Gemini CLI"
        case "copilot": return "Copilot CLI"
        case "droid": return "Factory Droid"
        case "qwen": return "Qwen Code"
        default: return agent
        }
    }

    /// "Claude Code wants to run Bash".
    static func title(_ notice: Notice) -> String {
        let tool = notice.permission?.tool ?? ""
        let what = tool.isEmpty ? "a tool" : tool
        return "\(display(notice.agent)) wants to run \(what)"
    }
}

/// Phone → daemon application requests (allowlist; nothing else is ever sent).
enum AppRequest: Equatable {
    case list
    /// Lightweight heartbeat; the answer is `ok` with no list.
    case ping
    case peek(notice: String)
    case reply(notice: String, state: String, text: String)
    case dismiss(notice: String)
    case snooze(notice: String, minutes: Int)
    /// Hex APNs token. An empty token asks the daemon to stop pushing to this device.
    case apns(token: String)
    /// Allow once: the computer presses the agent's allow-once key (never Enter).
    /// `details` is the hash of the full request the screen showed, or empty.
    case allow(notice: String, eventSeq: UInt64, auth: String, details: String = "")
    /// The full request of one open prompt (`permission-details-v1`).
    case permissionDetails(notice: String, eventSeq: UInt64)
    /// Deny: the computer presses Esc.
    case deny(notice: String, eventSeq: UInt64, auth: String)
    /// Read-only project review (`remote-review-v1`).
    case reviewSummary(project: String)
    case reviewChanges(project: String, scope: ReviewScope)
    case reviewDiff(project: String, path: String, scope: ReviewScope, auth: String = "", openCtr: UInt64 = 0)
    case reviewTree(project: String, path: String, auth: String = "", openCtr: UInt64 = 0)
    case reviewSearch(project: String, query: String)
    /// `rev`: full commit hash to read the file at; empty reads the current file.
    case reviewPreview(project: String, path: String, rev: String = "", auth: String = "", openCtr: UInt64 = 0)
    case reviewHistory(project: String, path: String, auth: String = "", openCtr: UInt64 = 0)
    case reviewBlame(project: String, path: String, auth: String = "", openCtr: UInt64 = 0)
    case reviewCommit(project: String, hash: String, auth: String = "", openCtr: UInt64 = 0)
    /// Cancels one queued or running review request on this phone session.
    case reviewCancel(request: Int)

    /// Review requests can be canceled on the computer when the Task ends.
    var isReview: Bool {
        switch self {
        case .reviewSummary, .reviewChanges, .reviewDiff, .reviewTree, .reviewSearch,
             .reviewPreview, .reviewHistory, .reviewBlame, .reviewCommit:
            return true
        default:
            return false
        }
    }

    func json(id: Int) throws -> Data {
        var object: [String: Any] = ["id": id]
        switch self {
        case .list:
            object["op"] = "list"
        case .ping:
            object["op"] = "ping"
        case let .peek(notice):
            object["op"] = "peek"
            object["notice"] = notice
        case let .reply(notice, state, text):
            object["op"] = "reply"
            object["notice"] = notice
            object["state"] = state
            object["text"] = ReplyText.sanitize(text)
        case let .dismiss(notice):
            object["op"] = "dismiss"
            object["notice"] = notice
        case let .snooze(notice, minutes):
            object["op"] = "snooze"
            object["notice"] = notice
            object["minutes"] = minutes
        case let .apns(token):
            object["op"] = "apns"
            object["token"] = token
        case let .allow(notice, eventSeq, auth, details):
            object["op"] = "allow"
            object["notice"] = notice
            object["event_seq"] = eventSeq
            object["auth"] = auth
            if !details.isEmpty { object["details"] = details }
        case let .permissionDetails(notice, eventSeq):
            object["op"] = "permission_details"
            object["notice"] = notice
            object["event_seq"] = eventSeq
        case let .deny(notice, eventSeq, auth):
            object["op"] = "deny"
            object["notice"] = notice
            object["event_seq"] = eventSeq
            object["auth"] = auth
        case let .reviewSummary(project):
            object["op"] = "review_summary"
            object["project"] = project
        case let .reviewChanges(project, scope):
            object["op"] = "review_changes"
            object["project"] = project
            object["scope"] = scope.rawValue
        case let .reviewDiff(project, path, scope, auth, openCtr):
            object["op"] = "review_diff"
            object["project"] = project
            object["path"] = path
            object["scope"] = scope.rawValue
            object["auth"] = auth
            object["open_ctr"] = openCtr
        case let .reviewTree(project, path, auth, openCtr):
            object["op"] = "review_tree"
            object["project"] = project
            object["path"] = path
            object["auth"] = auth
            object["open_ctr"] = openCtr
        case let .reviewSearch(project, query):
            object["op"] = "review_search"
            object["project"] = project
            object["query"] = query
        case let .reviewPreview(project, path, rev, auth, openCtr):
            object["op"] = "review_preview"
            object["project"] = project
            object["path"] = path
            if !rev.isEmpty { object["rev"] = rev }
            object["auth"] = auth
            object["open_ctr"] = openCtr
        case let .reviewHistory(project, path, auth, openCtr):
            object["op"] = "review_history"
            object["project"] = project
            object["path"] = path
            object["auth"] = auth
            object["open_ctr"] = openCtr
        case let .reviewBlame(project, path, auth, openCtr):
            object["op"] = "review_blame"
            object["project"] = project
            object["path"] = path
            object["auth"] = auth
            object["open_ctr"] = openCtr
        case let .reviewCommit(project, hash, auth, openCtr):
            object["op"] = "review_commit"
            object["project"] = project
            object["hash"] = hash
            object["auth"] = auth
            object["open_ctr"] = openCtr
        case let .reviewCancel(request):
            object["op"] = "review_cancel"
            object["request"] = request
        }
        return try JSONSerialization.data(withJSONObject: object, options: [.sortedKeys])
    }
}

/// Daemon → phone: a response (`id` set) or an unsolicited message (`op` set).
struct IncomingMessage: Decodable, Equatable {
    let id: Int?
    let ok: Bool?
    let error: String?
    let op: String?
    let items: [Notice]?
    let screen: String?
    /// `paired` message: the push key (base64url, 32 bytes).
    let pushKey: String?
    /// `notices` and `list`: what the computer supports.
    let capabilities: [String]?
    /// `remote-review-v1` result.
    let review: ReviewPayload?
    /// Human-readable reason for a failed request.
    let message: String?

    private enum CodingKeys: String, CodingKey {
        case id, ok, error, op, items, screen, capabilities, review, message
        case pushKey = "push_key"
    }

    static func decode(_ data: Data) throws -> IncomingMessage {
        try JSONDecoder().decode(IncomingMessage.self, from: data)
    }
}

/// Plain text for a daemon error code.
enum RemoteErrorText {
    static func text(_ code: String) -> String {
        switch code {
        case "stale": return "The notice changed on the computer. Nothing was typed."
        case "not_found": return "The notice is gone."
        case "unsupported_agent": return "This agent cannot be answered from the iPhone. Nothing was sent."
        case "truncated": return PermissionPrompt.hiddenDetailsText + " Nothing was sent."
        case "details": return "The full request changed or is not available now. Nothing was sent."
        case "limit": return "Too many requests. Wait a moment and try again."
        case "unsupported": return ReviewErrorText.text("unsupported") ?? "Not supported."
        case "forbidden": return ReviewErrorText.text("forbidden") ?? "Not allowed."
        case "timeout": return "The computer did not answer."
        default: return "The computer refused: \(code)."
        }
    }
}
