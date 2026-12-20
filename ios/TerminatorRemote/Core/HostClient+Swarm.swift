import Foundation

/// Agent Swarm board operations for one paired computer (`remote-swarm-v1`).
extension HostClient {
    /// True when this computer advertises `remote-swarm-v1`.
    var swarmAccess: Bool {
        capabilities.contains(SwarmCapability.swarm)
    }

    func loadSwarmBoards() async throws -> [SwarmBoardSummary] {
        try await swarmCall(.list).swarmBoards ?? []
    }

    func loadSwarmBoard(_ boardId: String) async throws -> SwarmBoardDetail {
        guard let board = try await swarmCall(.snapshot(board: boardId)).swarmBoard else {
            throw RPCError.refused("not_found")
        }
        return board
    }

    /// Tasks changed after `since`. An older computer refuses the op
    /// (`invalid`); see `SwarmChangesSupport.isUnsupported`.
    func loadSwarmChanges(board: String, since: UInt64) async throws -> SwarmChanges {
        guard let changes = try await swarmCall(.changes(board: board, since: since)).swarmChanges else {
            throw RPCError.refused("invalid")
        }
        return changes
    }

    func loadSwarmThread(board: String, task: String) async throws -> SwarmThread {
        guard let thread = try await swarmCall(.read(board: board, task: task)).swarmThread else {
            throw RPCError.refused("not_found")
        }
        return thread
    }

    func decideSwarmTask(board: String, task: String, answer: String) async throws {
        let auth = try await swarmWriteAuth("swarm_decide", board: board, task: task, text: answer, reason: "Answer a swarm decision on \(name)")
        _ = try await swarmCall(.decide(board: board, task: task, answer: answer, auth: auth))
    }

    func postSwarmComment(board: String, task: String, text: String) async throws {
        let auth = try await swarmWriteAuth("swarm_post", board: board, task: task, text: text, reason: "Post to a swarm task on \(name)")
        _ = try await swarmCall(.post(board: board, task: task, text: text, auth: auth))
    }

    func unblockSwarmTask(board: String, task: String, answer: String?) async throws {
        // An empty answer is not sent, so it is not signed either.
        let sent = answer.flatMap { $0.isEmpty ? nil : $0 }
        let auth = try await swarmWriteAuth("swarm_unblock", board: board, task: task, text: sent, reason: "Unblock a swarm task on \(name)")
        _ = try await swarmCall(.unblock(board: board, task: task, answer: answer, auth: auth))
    }

    func stopSwarmBoard(_ boardId: String) async throws {
        let auth = try await swarmWriteAuth("swarm_stop", board: boardId, task: nil, reason: "Stop a swarm on \(name)")
        _ = try await swarmCall(.stop(board: boardId, auth: auth))
    }

    /// A fresh Face ID signature for one write, bound to this Noise session,
    /// the operation, its target and the SHA-256 of `text`. Computers without
    /// `remote-swarm-auth-v1` do not check it, so none is asked for.
    private func swarmWriteAuth(
        _ kind: String, board: String, task: String?, text: String? = nil, reason: String
    ) async throws -> SwarmAuth? {
        guard capabilities.contains(SwarmCapability.auth) else { return nil }
        let signed = SwarmRequest.signing(kind: kind, board: board, task: task, text: text)
        let (sig, ctr) = try await signOpen(kind: signed.kind, session: signed.target, mode: "control", reason: reason)
        return SwarmAuth(sig: sig, ctr: ctr)
    }

    private func swarmCall(_ request: SwarmRequest) async throws -> SwarmReply {
        guard let current = rpc else { throw RPCError.closed }
        await awaitOutbound()
        guard self.rpc === current else { throw RPCError.closed }
        return try await current.call(swarm: request)
    }
}

/// Fallback rule for `swarm_changes` on computers that predate it.
enum SwarmChangesSupport {
    /// An older daemon cannot decode the op and answers `invalid`; a daemon
    /// that refuses it for scope answers `unsupported`. Both mean: use
    /// `swarm_snapshot` instead.
    static func isUnsupported(_ error: Error) -> Bool {
        switch error {
        case let RPCError.refused(code), let RPCError.refusedMessage(code, _):
            return code == "invalid" || code == "unsupported"
        default:
            return false
        }
    }
}
