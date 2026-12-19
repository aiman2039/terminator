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
}
