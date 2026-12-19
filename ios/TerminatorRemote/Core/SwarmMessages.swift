import Foundation

/// Capabilities advertised by the computer for Agent Swarm boards.
enum SwarmCapability {
    static let swarm = "remote-swarm-v1"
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

    var isRunning: Bool { status == "running" }

    private enum CodingKeys: String, CodingKey {
        case id, name, status, ready, claimed, blocked, done, failed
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

    var id: String { key }
    var isDecision: Bool { channel == "decisions" }

    private enum CodingKeys: String, CodingKey {
        case key, channel, role, brief, state, needs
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
    let status: String
    let maxWorkers: UInt32
    let autoWorktree: Bool
    let leadSession: String?
    let scope: String
    let tasks: [SwarmTask]

    var canControl: Bool { scope == "control" }
    var isRunning: Bool { status == "running" }

    private enum CodingKeys: String, CodingKey {
        case id, name, goal, status, scope, tasks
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

/// Daemon response payload for `remote-swarm-v1` requests.
struct SwarmReply: Decodable {
    let swarmBoards: [SwarmBoardSummary]?
    let swarmBoard: SwarmBoardDetail?
    let swarmThread: SwarmThread?

    private enum CodingKeys: String, CodingKey {
        case swarmBoards = "swarm_boards"
        case swarmBoard = "swarm_board"
        case swarmThread = "swarm_thread"
    }

    static func decode(_ data: Data) throws -> SwarmReply {
        try JSONDecoder().decode(SwarmReply.self, from: data)
    }
}

/// Phone → daemon Swarm requests (`remote-swarm-v1`). Never launches or starts agents.
enum SwarmRequest: Equatable {
    case list
    case snapshot(board: String)
    case read(board: String, task: String)
    case decide(board: String, task: String, answer: String)
    case post(board: String, task: String, text: String)
    case unblock(board: String, task: String, answer: String?)
    case stop(board: String)

    func object() -> [String: Any] {
        switch self {
        case .list:
            return ["op": "swarm_list"]
        case let .snapshot(board):
            return ["op": "swarm_snapshot", "board": board]
        case let .read(board, task):
            return ["op": "swarm_read", "board": board, "task": task]
        case let .decide(board, task, answer):
            return ["op": "swarm_decide", "board": board, "task": task, "answer": answer]
        case let .post(board, task, text):
            return ["op": "swarm_post", "board": board, "task": task, "text": text]
        case let .unblock(board, task, answer):
            var dict: [String: Any] = ["op": "swarm_unblock", "board": board, "task": task]
            if let answer, !answer.isEmpty { dict["answer"] = answer }
            return dict
        case let .stop(board):
            return ["op": "swarm_stop", "board": board]
        }
    }
}
