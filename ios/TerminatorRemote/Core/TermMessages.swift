import Foundation

/// A project where the phone may open a terminal.
struct ProjectInfo: Decodable, Hashable, Identifiable {
    let id: String
    let name: String
    let remote: Bool
    /// A local project whose folder is missing on the computer.
    let missing: Bool

    private enum Keys: String, CodingKey { case id, name, remote, missing }

    init(id: String, name: String, remote: Bool = false, missing: Bool = false) {
        self.id = id
        self.name = name
        self.remote = remote
        self.missing = missing
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        id = try c.decode(String.self, forKey: .id)
        name = try c.decodeIfPresent(String.self, forKey: .name) ?? id
        remote = try c.decodeIfPresent(Bool.self, forKey: .remote) ?? false
        missing = try c.decodeIfPresent(Bool.self, forKey: .missing) ?? false
    }
}

/// A computer session as `hosts_info` lists it.
struct SessionInfo: Decodable, Hashable, Identifiable {
    let id: String
    let project: String
    let label: String
    /// `shell`, `editor` or `agent`. Editors are view only.
    let kind: String
    let agent: String?
    let agentState: String?
    let live: Bool
    let rows: Int
    let cols: Int
    let desktopAttached: Bool
    let chat: Bool
    let controller: String?
    /// One line: the agent's current step or the last terminal line. Absent
    /// on older daemons and for Notices-only devices.
    var activity: String? = nil
    /// Unix seconds of the last output or agent state change.
    var updatedAt: UInt64? = nil

    private enum CodingKeys: String, CodingKey {
        case id, project, label, kind, agent, live, rows, cols, chat, controller, activity
        case agentState = "agent_state"
        case desktopAttached = "desktop_attached"
        case updatedAt = "updated_at"
    }

    var updatedDate: Date? {
        guard let updatedAt, updatedAt > 0 else { return nil }
        return Date(timeIntervalSince1970: TimeInterval(updatedAt))
    }

    var viewOnly: Bool { kind == "editor" }

    /// Compact time since `updatedAt` ("now", "4 min", "2 h", "3 d"), or nil.
    func updatedAgo(now: Date = Date()) -> String? {
        guard let date = updatedDate else { return nil }
        let seconds = max(0, Int(now.timeIntervalSince(date)))
        switch seconds {
        case ..<60: return "now"
        case ..<3600: return "\(seconds / 60) min"
        case ..<86_400: return "\(seconds / 3600) h"
        default: return "\(seconds / 86_400) d"
        }
    }
}

struct HostsInfo: Decodable, Equatable {
    let projects: [ProjectInfo]
    let sessions: [SessionInfo]
    /// `notices`, `view` or `control`.
    let scope: String
    /// Agent turns completed since midnight on the computer; absent on older daemons.
    var doneToday: Int? = nil

    private enum CodingKeys: String, CodingKey {
        case projects, sessions, scope
        case doneToday = "done_today"
    }

    var canControl: Bool { scope == "control" }
    /// View or Full control: read-only review is allowed.
    var canView: Bool { scope == "view" || scope == "control" }
}

/// `term_open`, `chat_open` and `resume` result.
struct Opened: Decodable, Equatable {
    let stream: UInt32
    let resume: String
    let mode: String?
    let rows: Int?
    let cols: Int?
    let sizeOwner: String?
    let agent: String?

    private enum CodingKeys: String, CodingKey {
        case stream, resume, mode, rows, cols, agent
        case sizeOwner = "size_owner"
    }
}

struct ChatTool: Decodable, Hashable {
    let name: String
    let summary: String?
    let inputPreview: String?
    let resultPreview: String?
    let error: Bool?

    private enum CodingKeys: String, CodingKey {
        case name, summary, error
        case inputPreview = "input_preview"
        case resultPreview = "result_preview"
    }
}

/// One chat turn; a later turn with the same `index` replaces it.
struct ChatTurn: Decodable, Hashable, Identifiable {
    let index: UInt64
    /// `user`, `assistant`, `thinking`, `tool`, `diff` or `notice`.
    let role: String
    let text: String?
    let tool: ChatTool?
    let path: String?
    let unified: String?

    var id: UInt64 { index }
}

/// What the full-screen session view opens.
struct OpenedScreen: Identifiable {
    let session: SessionInfo
    let control: Bool

    var id: String { session.id }
}

/// Terminal and chat fields of a daemon message (responses and events).
struct TermMessage: Decodable {
    let op: String?
    let hosts: HostsInfo?
    let opened: Opened?
    let stream: UInt32?
    let chat: UInt32?
    let rows: Int?
    let cols: Int?
    let sizeOwner: String?
    let mode: String?
    let reason: String?
    let turns: [ChatTurn]?
    let first: UInt64?
    let agentState: String?
    /// True when the daemon sent `agent_state`, including an explicit null.
    let agentStatePresent: Bool
    let request: Int?
    let session: String?
    let error: String?

    private enum CodingKeys: String, CodingKey {
        case op, hosts, opened, stream, chat, rows, cols, mode, reason, turns, first, request, session, error
        case sizeOwner = "size_owner"
        case agentState = "agent_state"
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        op = try c.decodeIfPresent(String.self, forKey: .op)
        hosts = try c.decodeIfPresent(HostsInfo.self, forKey: .hosts)
        opened = try c.decodeIfPresent(Opened.self, forKey: .opened)
        stream = try c.decodeIfPresent(UInt32.self, forKey: .stream)
        chat = try c.decodeIfPresent(UInt32.self, forKey: .chat)
        rows = try c.decodeIfPresent(Int.self, forKey: .rows)
        cols = try c.decodeIfPresent(Int.self, forKey: .cols)
        sizeOwner = try c.decodeIfPresent(String.self, forKey: .sizeOwner)
        mode = try c.decodeIfPresent(String.self, forKey: .mode)
        reason = try c.decodeIfPresent(String.self, forKey: .reason)
        turns = try c.decodeIfPresent([ChatTurn].self, forKey: .turns)
        first = try c.decodeIfPresent(UInt64.self, forKey: .first)
        agentState = try c.decodeIfPresent(String.self, forKey: .agentState)
        agentStatePresent = c.contains(.agentState)
        request = try c.decodeIfPresent(Int.self, forKey: .request)
        session = try c.decodeIfPresent(String.self, forKey: .session)
        error = try c.decodeIfPresent(String.self, forKey: .error)
    }

    static func decode(_ data: Data) throws -> TermMessage {
        try JSONDecoder().decode(TermMessage.self, from: data)
    }

    static let eventOps: Set<String> = ["term_size", "term_mode", "term_end", "chat_turns", "chat_end", "term_created"]
}

/// Phone → daemon terminal and chat requests.
enum TermRequest: Equatable {
    case hostsInfo
    case termOpen(session: String, mode: String, take: Bool, auth: String, openCtr: UInt64)
    case resume(stream: UInt32, resume: String, lastOff: UInt64)
    case ack(stream: UInt32, off: UInt64)
    case pause(stream: UInt32)
    case unpause(stream: UInt32)
    case close(stream: UInt32)
    case resize(stream: UInt32, rows: Int, cols: Int)
    case paste(stream: UInt32, text: String)
    case create(project: String)
    case projectAdd(path: String)
    case chatOpen(session: String, auth: String, openCtr: UInt64)
    case chatClose(chat: UInt32)
    case chatSend(chat: UInt32, text: String, submit: Bool, state: String)

    func object() -> [String: Any] {
        switch self {
        case .hostsInfo: return ["op": "hosts_info"]
        case let .termOpen(session, mode, take, auth, ctr):
            return ["op": "term_open", "session": session, "mode": mode, "take": take, "auth": auth, "open_ctr": ctr]
        case let .resume(stream, resume, lastOff):
            return ["op": "resume", "stream": stream, "resume": resume, "last_off": lastOff]
        case let .ack(stream, off): return ["op": "term_ack", "stream": stream, "off": off]
        case let .pause(stream): return ["op": "term_pause", "stream": stream]
        case let .unpause(stream): return ["op": "term_unpause", "stream": stream]
        case let .close(stream): return ["op": "term_close", "stream": stream]
        case let .resize(stream, rows, cols): return ["op": "term_resize", "stream": stream, "rows": rows, "cols": cols]
        case let .paste(stream, text): return ["op": "term_paste", "stream": stream, "text": text]
        case let .create(project): return ["op": "term_create", "project": project]
        case let .projectAdd(path): return ["op": "project_add", "path": path]
        case let .chatOpen(session, auth, ctr):
            return ["op": "chat_open", "session": session, "auth": auth, "open_ctr": ctr]
        case let .chatClose(chat): return ["op": "chat_close", "chat": chat]
        case let .chatSend(chat, text, submit, state):
            return ["op": "chat_send", "chat": chat, "text": text, "submit": submit, "state": state]
        }
    }
}

/// Plain text for terminal error codes.
enum TermErrorText {
    static func text(_ code: String) -> String? {
        switch code {
        case "forbidden": return "The computer does not allow this. Check Settings → iPhone on the computer."
        case "auth": return "Face ID check failed. Try again."
        case "busy": return "Another iPhone controls this terminal."
        case "limit": return "Too many open terminals or requests. Close one and try again."
        case "size_owned": return "A desktop window holds the size of this terminal."
        case "no_chat": return "No agent chat for this terminal."
        case "stale": return "The agent changed state. Nothing was typed."
        default: return nil
        }
    }

    static func ended(_ reason: String) -> String {
        switch reason {
        case "exited": return "The program ended."
        case "revoked": return "This iPhone was removed on the computer."
        case "scope": return "Terminal access was turned off on the computer."
        case "desktop_stop": return "Stopped on the computer."
        case "policy": return "Your organization's policy does not allow this relay."
        case "closed": return "Closed."
        default: return "The stream ended."
        }
    }
}
