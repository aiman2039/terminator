import ActivityKit
import Testing
@testable import TerminatorRemote

struct NowTests {
    private func board(status: String, done: Int, decisions: Int = 0) -> SwarmBoardSummary {
        SwarmBoardSummary(
            id: "b", name: "auth", projectId: "p", status: status,
            ready: 1, claimed: 2, blocked: 1, done: done, failed: 0,
            decisionsWaiting: decisions, createdAt: 1
        )
    }

    @Test func liveActivitySummaryShowsCountsOnly() {
        let state = ProgressActivityAttributes.ContentState(working: 3, needsYou: 1, swarmDone: 4, swarmTotal: 7)
        #expect(state.summary == "Working 3 · Needs you 1 · Swarm 4/7")
        let noSwarm = ProgressActivityAttributes.ContentState(working: 2, needsYou: 0, swarmDone: 0, swarmTotal: 0)
        #expect(noSwarm.summary == "Working 2 · Needs you 0")
    }

    @Test func boardTotalsAndActivity() {
        let running = NowBoard(host: "h", board: board(status: "running", done: 3))
        #expect(running.total == 7)
        #expect(running.isActive)
        #expect(!NowBoard(host: "h", board: board(status: "stopped", done: 3)).isActive)
        #expect(NowBoard(host: "h", board: board(status: "stopped", done: 3, decisions: 1)).isActive)
    }

    @Test func offlineComputersDoNotHoldTheCounts() {
        #expect(!NowModel.holdsCounts(status: .offline("gone"), loaded: false, connectingFor: 0))
        #expect(!NowModel.holdsCounts(status: .locked, loaded: false, connectingFor: 0))
        #expect(!NowModel.holdsCounts(status: .offline("gone"), loaded: true, connectingFor: 999))
    }

    @Test func onlineComputersHoldOnlyUntilTheirFirstRefresh() {
        #expect(NowModel.holdsCounts(status: .online, loaded: false, connectingFor: 0))
        // A refresh that failed still counts as loaded, so it does not freeze.
        #expect(!NowModel.holdsCounts(status: .online, loaded: true, connectingFor: 0))
    }

    @Test func connectingComputersHoldOnlyForTheGrace() {
        let grace = NowModel.connectGrace
        for status: LinkStatus in [.idle, .connecting, .waitingForComputer] {
            #expect(NowModel.isConnecting(status))
            #expect(NowModel.holdsCounts(status: status, loaded: false, connectingFor: 0))
            #expect(!NowModel.holdsCounts(status: status, loaded: true, connectingFor: grace))
        }
        #expect(!NowModel.isConnecting(.online))
        #expect(!NowModel.isConnecting(.offline("gone")))
    }

    @Test func shownActivityStatesUpdateInPlace() {
        #expect(ProgressActivityController.isShown(.active))
        #expect(ProgressActivityController.isShown(.stale))
        #expect(!ProgressActivityController.isShown(.dismissed))
        #expect(!ProgressActivityController.isShown(.ended))
    }
}
