import XCTest
@testable import TerminatorRemote

final class SwarmWireTests: XCTestCase {
    func testSwarmRequestsEncodeAllowlistedOps() {
        let list = SwarmRequest.list.object()
        XCTAssertEqual(list["op"] as? String, "swarm_list")

        let decide = SwarmRequest.decide(board: "swarm-1", task: "ship", answer: "yes").object()
        XCTAssertEqual(decide["op"] as? String, "swarm_decide")
        XCTAssertEqual(decide["board"] as? String, "swarm-1")
        XCTAssertEqual(decide["task"] as? String, "ship")
        XCTAssertEqual(decide["answer"] as? String, "yes")

        let stop = SwarmRequest.stop(board: "swarm-1").object()
        XCTAssertEqual(stop["op"] as? String, "swarm_stop")
        XCTAssertEqual(stop["board"] as? String, "swarm-1")
        XCTAssertNil(stop["auth"], "an older computer gets no signature fields")
    }

    func testSwarmWritesCarryTheirSignatureAndSignTheirTarget() {
        let auth = SwarmAuth(sig: "sig", ctr: 7)
        let decide = SwarmRequest.decide(board: "b1", task: "t1", answer: "ship", auth: auth).object()
        XCTAssertEqual(decide["auth"] as? String, "sig")
        XCTAssertEqual(decide["open_ctr"] as? UInt64, 7)
        let stop = SwarmRequest.stop(board: "b1", auth: auth).object()
        XCTAssertEqual(stop["open_ctr"] as? UInt64, 7)
        XCTAssertNil(SwarmRequest.read(board: "b1", task: "t1").object()["auth"])
        let task = SwarmRequest.signing(kind: "swarm_decide", board: "b1", task: "t1")
        XCTAssertEqual(task.target, "b1/t1")
        XCTAssertEqual(SwarmRequest.signing(kind: "swarm_stop", board: "b1", task: nil).target, "b1")
        // The answer is signed as its SHA-256 (same vector as relay-proto).
        XCTAssertEqual(
            SwarmRequest.signing(kind: "swarm_decide", board: "b1", task: "t1", text: "ship").target,
            "b1/t1#e5d5b971139eefeb36d6edb9938fa246740c90da2003626487eb2d5d9646aec6"
        )
    }

    func testSwarmReplyDecodesBoardsAndThreads() throws {
        let json = """
        {
          "id": 4,
          "ok": true,
          "swarm_boards": [{
            "id": "swarm-1",
            "name": "API Refactor",
            "project_id": "p1",
            "status": "running",
            "ready": 2,
            "claimed": 1,
            "blocked": 1,
            "done": 3,
            "failed": 0,
            "decisions_waiting": 1,
            "created_at": 1700000000
          }]
        }
        """
        let reply = try SwarmReply.decode(Data(json.utf8))
        XCTAssertEqual(reply.swarmBoards?.count, 1)
        XCTAssertEqual(reply.swarmBoards?.first?.decisionsWaiting, 1)
        XCTAssertEqual(reply.swarmBoards?.first?.isRunning, true)
    }

    func testChangesRequestEncodesBoardAndSince() {
        let changes = SwarmRequest.changes(board: "swarm-1", since: 1_700_000_000).object()
        XCTAssertEqual(changes["op"] as? String, "swarm_changes")
        XCTAssertEqual(changes["board"] as? String, "swarm-1")
        XCTAssertEqual(changes["since"] as? UInt64, 1_700_000_000)
    }

    func testNewTaskAndBoardFieldsDecodeAndStayOptional() throws {
        let json = """
        {
          "id": 5, "ok": true,
          "swarm_boards": [{
            "id": "s", "name": "n", "project_id": "p", "status": "running",
            "ready": 1, "claimed": 1, "blocked": 1, "done": 2, "failed": 0,
            "decisions_waiting": 1, "created_at": 1, "total": 9
          }],
          "swarm_board": {
            "id": "s", "name": "n", "goal": "g", "project_id": "p", "status": "running",
            "max_workers": 2, "auto_worktree": true, "scope": "control", "revision": 1700000050,
            "tasks": [
              {"key": "ship", "channel": "decisions", "role": "decision", "brief": "Ship?",
               "state": "blocked", "created_by": "lead", "updated_at": 1700000050,
               "block_reason": "Ship?", "activity": "[awaiting_approval] Ship?",
               "recommendation": "Ship today", "options": ["Ship today", "Wait"]},
              {"key": "t1", "channel": "work", "role": "worker", "brief": "Build",
               "state": "claimed", "created_by": "lead", "updated_at": 1700000040}
            ]
          }
        }
        """
        let reply = try SwarmReply.decode(Data(json.utf8))
        XCTAssertEqual(reply.swarmBoards?.first?.taskCount, 9)
        let board = try XCTUnwrap(reply.swarmBoard)
        XCTAssertEqual(board.revision, 1_700_000_050)
        let ship = try XCTUnwrap(board.tasks.first)
        XCTAssertTrue(ship.isWaitingDecision)
        XCTAssertEqual(ship.recommendation, "Ship today")
        XCTAssertEqual(ship.options, ["Ship today", "Wait"])
        XCTAssertEqual(ship.activity, "[awaiting_approval] Ship?")
        let worker = try XCTUnwrap(board.tasks.last)
        XCTAssertNil(worker.activity)
        XCTAssertNil(worker.recommendation)
        XCTAssertEqual(worker.options, [])

        let old = """
        {"id": 6, "ok": true, "swarm_boards": [{
          "id": "s", "name": "n", "project_id": "p", "status": "stopped",
          "ready": 1, "claimed": 2, "blocked": 0, "done": 3, "failed": 1,
          "decisions_waiting": 0, "created_at": 1}]}
        """
        let oldReply = try SwarmReply.decode(Data(old.utf8))
        XCTAssertEqual(oldReply.swarmBoards?.first?.taskCount, 7)
    }

    func testChangesMergeReplacesAndAppendsTasks() throws {
        let snapshot = """
        {"id": 1, "ok": true, "swarm_board": {
          "id": "s", "name": "n", "goal": "", "project_id": "p", "status": "running",
          "max_workers": 1, "auto_worktree": false, "scope": "view",
          "tasks": [
            {"key": "a", "channel": "work", "role": "worker", "brief": "A", "state": "ready",
             "created_by": "lead", "updated_at": 10},
            {"key": "b", "channel": "work", "role": "worker", "brief": "B", "state": "ready",
             "created_by": "lead", "updated_at": 10}
          ]}}
        """
        let board = try XCTUnwrap(SwarmReply.decode(Data(snapshot.utf8)).swarmBoard)
        XCTAssertNil(board.revision)
        let delta = """
        {"id": 2, "ok": true, "swarm_changes": {
          "board": "s", "status": "stopped", "revision": 20, "total": 3,
          "tasks": [
            {"key": "b", "channel": "work", "role": "worker", "brief": "B", "state": "done",
             "created_by": "lead", "updated_at": 20, "activity": "Tests pass"},
            {"key": "c", "channel": "work", "role": "worker", "brief": "C", "state": "ready",
             "created_by": "lead", "updated_at": 20}
          ]}}
        """
        let changes = try XCTUnwrap(SwarmReply.decode(Data(delta.utf8)).swarmChanges)
        XCTAssertFalse(changes.truncated)
        let merged = board.merged(with: changes)
        XCTAssertEqual(merged.tasks.map(\.key), ["a", "b", "c"])
        XCTAssertEqual(merged.tasks[1].state, "done")
        XCTAssertEqual(merged.tasks[1].activity, "Tests pass")
        XCTAssertEqual(merged.status, "stopped")
        XCTAssertEqual(merged.revision, 20)
    }

    func testOlderComputersFallBackToSnapshots() {
        XCTAssertTrue(SwarmChangesSupport.isUnsupported(RPCError.refused("invalid")))
        XCTAssertTrue(SwarmChangesSupport.isUnsupported(RPCError.refused("unsupported")))
        XCTAssertFalse(SwarmChangesSupport.isUnsupported(RPCError.refused("not_found")))
        XCTAssertFalse(SwarmChangesSupport.isUnsupported(RPCError.timeout))
    }
}
