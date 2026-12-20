import CryptoKit
import Foundation

/// Capabilities advertised by the computer for Agent Swarm boards.
enum SwarmCapability {
    static let swarm = "remote-swarm-v1"
    /// The computer requires a fresh Face ID signature on every write.
    static let auth = "remote-swarm-auth-v1"
}

/// A fresh device signature for one swarm write (`remote-swarm-auth-v1`):
/// an open signature over the operation (`kind`), its target (see
/// `SwarmRequest.signing`), mode `control` and a growing counter.
struct SwarmAuth: Equatable {
    let sig: String
    let ctr: UInt64
}

/// Summary of one Swarm board from `swarm_list`.
struct SwarmBoardSummary: Decodable, Hashable, Identifiable {
    let id: String
    let name: String
    let projectId: String
    let status: String
    let ready: Int
    let claimed: Int
    let blocked: Int
    let done: Int
    let failed: Int
    let decisionsWaiting: Int
    let createdAt: UInt64
    /// All tasks on the board; older computers omit it.
    var total: Int? = nil

    var isRunning: Bool { status == "running" }
    var taskCount: Int { total ?? (ready + claimed + blocked + done + failed) }

    private enum CodingKeys: String, CodingKey {
        case id, name, status, ready, claimed, blocked, done, failed, total
        case projectId = "project_id"
        case decisionsWaiting = "decisions_waiting"
        case createdAt = "created_at"
    }
}

/// One task on a Swarm board.
struct SwarmTask: Decodable, Hashable, Identifiable {
    let key: String
    let channel: String
    let role: String
    let brief: String
    let state: String
    let needs: [String]
    let claimedBy: String?
    let leaseUntil: UInt64?
    let blockKind: String?
    let blockReason: String?
    let resultNote: String?
    let worktreeName: String?
    let sessionId: String?
    let createdBy: String
    let updatedAt: UInt64
    /// Latest non-system thread message, one line (newer computers only).
    let activity: String?
    /// Blocked task: the recommended answer parsed from the question.
    let recommendation: String?
    /// Blocked task: two or more answer options parsed from the question.
    let options: [String]

    var id: String { key }
    var isDecision: Bool { channel == "decisions" }
    var isWaitingDecision: Bool { isDecision && state == "blocked" }

    private enum CodingKeys: String, CodingKey {
        case key, channel, role, brief, state, needs, activity, recommendation, options
        case claimedBy = "claimed_by"
        case leaseUntil = "lease_until"
        case blockKind = "block_kind"
        case blockReason = "block_reason"
        case resultNote = "result_note"
        case worktreeName = "worktree_name"
        case sessionId = "session_id"
        case createdBy = "created_by"
        case updatedAt = "updated_at"
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        key = try c.decode(String.self, forKey: .key)
        channel = try c.decodeIfPresent(String.self, forKey: .channel) ?? "work"
        role = try c.decodeIfPresent(String.self, forKey: .role) ?? "worker"
        brief = try c.decodeIfPresent(String.self, forKey: .brief) ?? ""
        state = try c.decodeIfPresent(String.self, forKey: .state) ?? "ready"
        needs = try c.decodeIfPresent([String].self, forKey: .needs) ?? []
        claimedBy = try c.decodeIfPresent(String.self, forKey: .claimedBy)
        leaseUntil = try c.decodeIfPresent(UInt64.self, forKey: .leaseUntil)
        blockKind = try c.decodeIfPresent(String.self, forKey: .blockKind)
        blockReason = try c.decodeIfPresent(String.self, forKey: .blockReason)
        resultNote = try c.decodeIfPresent(String.self, forKey: .resultNote)
        worktreeName = try c.decodeIfPresent(String.self, forKey: .worktreeName)
        sessionId = try c.decodeIfPresent(String.self, forKey: .sessionId)
        createdBy = try c.decodeIfPresent(String.self, forKey: .createdBy) ?? "lead"
        updatedAt = try c.decodeIfPresent(UInt64.self, forKey: .updatedAt) ?? 0
        activity = try c.decodeIfPresent(String.self, forKey: .activity)
        recommendation = try c.decodeIfPresent(String.self, forKey: .recommendation)
        options = try c.decodeIfPresent([String].self, forKey: .options) ?? []
    }
}

/// One ordered message in a Swarm task thread.
struct SwarmMessage: Decodable, Hashable, Identifiable {
    let id: Int64
    let author: String
    let body: String
    let createdAt: UInt64

    var date: Date { Date(timeIntervalSince1970: TimeInterval(createdAt)) }

    private enum CodingKeys: String, CodingKey {
        case id, author, body
        case createdAt = "created_at"
    }
}

/// Full board snapshot returned by `swarm_snapshot`.
struct SwarmBoardDetail: Decodable, Equatable {
    let id: String
    let name: String
    let goal: String
    let projectId: String
    var status: String
    let maxWorkers: UInt32
    let autoWorktree: Bool
    let leadSession: String?
    let scope: String
    var tasks: [SwarmTask]
    /// Largest task `updated_at`; nil from older computers.
    var revision: UInt64?

    var canControl: Bool { scope == "control" }
    var isRunning: Bool { status == "running" }

    /// Replaces changed tasks by key and appends new ones, keeping board order.
    func merged(with changes: SwarmChanges) -> SwarmBoardDetail {
        var copy = self
        var byKey: [String: SwarmTask] = [:]
        for task in changes.tasks { byKey[task.key] = task }
        copy.tasks = tasks.map { byKey.removeValue(forKey: $0.key) ?? $0 }
        copy.tasks.append(contentsOf: changes.tasks.filter { byKey[$0.key] != nil })
        copy.status = changes.status
        copy.revision = max(revision ?? 0, changes.revision)
        return copy
    }

    private enum CodingKeys: String, CodingKey {
        case id, name, goal, status, scope, tasks, revision
        case projectId = "project_id"
        case maxWorkers = "max_workers"
        case autoWorktree = "auto_worktree"
        case leadSession = "lead_session"
    }
}

/// One task and its ordered messages returned by `swarm_read`.
struct SwarmThread: Decodable, Equatable {
    let task: SwarmTask
    let messages: [SwarmMessage]
}

/// Tasks changed after `since`, returned by `swarm_changes`.
struct SwarmChanges: Decodable, Equatable {
    let board: String
    let status: String
    let revision: UInt64
    let total: Int
    let tasks: [SwarmTask]
    /// Too many tasks changed; read the full snapshot instead.
    let truncated: Bool

    private enum CodingKeys: String, CodingKey {
        case board, status, revision, total, tasks, truncated
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        board = try c.decodeIfPresent(String.self, forKey: .board) ?? ""
        status = try c.decodeIfPresent(String.self, forKey: .status) ?? ""
        revision = try c.decodeIfPresent(UInt64.self, forKey: .revision) ?? 0
        total = try c.decodeIfPresent(Int.self, forKey: .total) ?? 0
        tasks = try c.decodeIfPresent([SwarmTask].self, forKey: .tasks) ?? []
        truncated = try c.decodeIfPresent(Bool.self, forKey: .truncated) ?? false
    }
}

/// Daemon response payload for `remote-swarm-v1` requests.
struct SwarmReply: Decodable {
    let swarmBoards: [SwarmBoardSummary]?
    let swarmBoard: SwarmBoardDetail?
    let swarmThread: SwarmThread?
    let swarmChanges: SwarmChanges?

    private enum CodingKeys: String, CodingKey {
        case swarmBoards = "swarm_boards"
        case swarmBoard = "swarm_board"
        case swarmThread = "swarm_thread"
        case swarmChanges = "swarm_changes"
    }

    static func decode(_ data: Data) throws -> SwarmReply {
        try JSONDecoder().decode(SwarmReply.self, from: data)
    }
}

/// Phone → daemon Swarm requests (`remote-swarm-v1`). Never launches or starts agents.
enum SwarmRequest: Equatable {
    case list
    case snapshot(board: String)
    case changes(board: String, since: UInt64)
    case read(board: String, task: String)
    case decide(board: String, task: String, answer: String, auth: SwarmAuth? = nil)
    case post(board: String, task: String, text: String, auth: SwarmAuth? = nil)
    case unblock(board: String, task: String, answer: String?, auth: SwarmAuth? = nil)
    case stop(board: String, auth: SwarmAuth? = nil)

    /// What a write signs: the operation name and its target: `board/task`
    /// plus `#` and the lowercase hex SHA-256 of the answer or comment when
    /// there is one, or `board` for stop.
    static func signing(kind: String, board: String, task: String?, text: String? = nil) -> (kind: String, target: String) {
        guard let task else { return (kind, board) }
        guard let text else { return (kind, "\(board)/\(task)") }
        let digest = SHA256.hash(data: Data(text.utf8)).map { String(format: "%02x", $0) }.joined()
        return (kind, "\(board)/\(task)#\(digest)")
    }

    func object() -> [String: Any] {
        var dict = body()
        if let auth = writeAuth {
            dict["auth"] = auth.sig
            dict["open_ctr"] = auth.ctr
        }
        return dict
    }

    private var writeAuth: SwarmAuth? {
        switch self {
        case let .decide(_, _, _, auth), let .post(_, _, _, auth), let .unblock(_, _, _, auth):
            return auth
        case let .stop(_, auth):
            return auth
        case .list, .snapshot, .changes, .read:
            return nil
        }
    }

    private func body() -> [String: Any] {
        switch self {
        case .list:
            return ["op": "swarm_list"]
        case let .snapshot(board):
            return ["op": "swarm_snapshot", "board": board]
        case let .changes(board, since):
            return ["op": "swarm_changes", "board": board, "since": since]
        case let .read(board, task):
            return ["op": "swarm_read", "board": board, "task": task]
        case let .decide(board, task, answer, _):
            return ["op": "swarm_decide", "board": board, "task": task, "answer": answer]
        case let .post(board, task, text, _):
            return ["op": "swarm_post", "board": board, "task": task, "text": text]
        case let .unblock(board, task, answer, _):
            var dict: [String: Any] = ["op": "swarm_unblock", "board": board, "task": task]
            if let answer, !answer.isEmpty { dict["answer"] = answer }
            return dict
        case let .stop(board, _):
            return ["op": "swarm_stop", "board": board]
        }
    }
}
