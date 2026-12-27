import ActivityKit
import Foundation
import Testing
@testable import TerminatorRemote

struct NowTests {
    private func board(
        id: String = "b",
        status: String,
        done: Int,
        decisions: Int = 0,
        createdAt: UInt64 = 1
    ) -> SwarmBoardSummary {
        SwarmBoardSummary(
            id: id, name: "auth", projectId: "p", status: status,
            ready: 1, claimed: 2, blocked: 1, done: done, failed: 0,
            decisionsWaiting: decisions, createdAt: createdAt
        )
    }

    @Test func dismissedSwarmStaysHiddenAcrossLoads() {
        let suite = "dismissed-swarms-" + UUID().uuidString
        let defaults = UserDefaults(suiteName: suite)!
        defer { defaults.removePersistentDomain(forName: suite) }
        let store = DismissedSwarms(defaults: defaults)
        #expect(store.all().isEmpty)
        #expect(store.hide("h/board-1") == ["h/board-1"])
        #expect(DismissedSwarms(defaults: defaults).all() == ["h/board-1"])
        // A running board with the same id shows its new run.
        #expect(store.sync(listed: ["h/board-1", "h/board-2"], active: ["h/board-1"], loadedHosts: ["h"]).isEmpty)
        // A list that has not loaded, or a computer that is offline, keeps the dismissal.
        store.hide("h/board-1")
        #expect(store.sync(listed: [], active: [], loadedHosts: []) == ["h/board-1"])
        #expect(store.sync(listed: [], active: [], loadedHosts: ["other"]) == ["h/board-1"])
        // A loaded computer that no longer lists the board drops its dismissal.
        #expect(store.sync(listed: [], active: [], loadedHosts: ["h"]).isEmpty)
        store.hide("h/board-1")
        store.hide("other/board-2")
        #expect(store.removeHost("h") == ["other/board-2"])
        store.clear()
        #expect(store.all().isEmpty)
    }

    @Test func earlierBoardsSkipDismissedStoppedBoards() {
        let running = NowBoard(host: "h", board: board(id: "run", status: "running", done: 0))
        let stopped = NowBoard(host: "h", board: board(id: "stop", status: "stopped", done: 0))
        let shown = NowBoard(host: "h", board: board(id: "shown", status: "stopped", done: 0))
        let earlier = NowBoardFilter.earlier(
            [running, stopped, shown], hidden: ["h/run", "h/stop"]
        )
        #expect(earlier.map(\.board.id) == ["shown"])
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
        #expect(!NowBoard(host: "h", board: board(status: "stopped", done: 3, decisions: 1)).isActive)
    }

    @Test func runningBoardsSortFirstThenDecisionsThenNewest() {
        let stoppedAsking = NowBoard(
            host: "h",
            board: board(id: "stopped", status: "stopped", done: 0, decisions: 4, createdAt: 99)
        )
        let runningQuiet = NowBoard(
            host: "h",
            board: board(id: "quiet", status: "running", done: 0, createdAt: 50)
        )
        let runningOne = NowBoard(
            host: "h",
            board: board(id: "one", status: "running", done: 0, decisions: 1, createdAt: 10)
        )
        let runningTwo = NowBoard(
            host: "h",
            board: board(id: "two", status: "running", done: 0, decisions: 2, createdAt: 5)
        )
        let runningNewest = NowBoard(
            host: "h",
            board: board(id: "newest", status: "running", done: 0, createdAt: 20)
        )
        let sorted = NowBoard.sorted([
            stoppedAsking, runningQuiet, runningTwo, runningOne, runningNewest,
        ])
        #expect(sorted.map(\.board.id) == ["two", "one", "quiet", "newest", "stopped"])
        #expect(sorted.filter(\.isActive).map(\.board.id) == ["two", "one", "quiet", "newest"])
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
