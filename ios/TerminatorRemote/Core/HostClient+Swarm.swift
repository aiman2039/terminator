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

    func loadSwarmThread(board: String, task: String) async throws -> SwarmThread {
        guard let thread = try await swarmCall(.read(board: board, task: task)).swarmThread else {
            throw RPCError.refused("not_found")
        }
        return thread
    }

    func decideSwarmTask(board: String, task: String, answer: String) async throws {
        _ = try await swarmCall(.decide(board: board, task: task, answer: answer))
    }

    func postSwarmComment(board: String, task: String, text: String) async throws {
        _ = try await swarmCall(.post(board: board, task: task, text: text))
    }

    func unblockSwarmTask(board: String, task: String, answer: String?) async throws {
        _ = try await swarmCall(.unblock(board: board, task: task, answer: answer))
    }

    func stopSwarmBoard(_ boardId: String) async throws {
        _ = try await swarmCall(.stop(board: boardId))
    }

    private func swarmCall(_ request: SwarmRequest) async throws -> SwarmReply {
        guard let current = rpc else { throw RPCError.closed }
        await awaitOutbound()
        guard self.rpc === current else { throw RPCError.closed }
        return try await current.call(swarm: request)
    }
}
