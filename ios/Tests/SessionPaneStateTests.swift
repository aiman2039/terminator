import Foundation
import Testing
@testable import TerminatorRemote

struct PaneLoadTrackerTests {
    @Test func startsAndReusesAnInFlightLoad() {
        var tracker = PaneLoadTracker()
        #expect(tracker.phase == .idle)
        #expect(tracker.needsLoad(hasModel: false))
        let generation = tracker.begin()
        #expect(generation == 1)
        #expect(tracker.phase == .loading(.faceID))
        #expect(!tracker.needsLoad(hasModel: false), "an in-flight load is reused, never restarted")
        #expect(!tracker.needsLoad(hasModel: true), "a pane switch reuses the same load")
        tracker.advance(to: .connecting, generation: generation)
        #expect(tracker.phase == .loading(.connecting))
        let succeeded = tracker.succeed(generation: generation)
        #expect(succeeded)
        #expect(tracker.phase == .ready)
        #expect(!tracker.needsLoad(hasModel: true))
        #expect(tracker.needsLoad(hasModel: false), "a ready tracker without a model must load")
    }

    @Test func staleResultsAreDiscarded() {
        var tracker = PaneLoadTracker()
        let first = tracker.begin()
        let second = tracker.begin()
        #expect(second == first + 1)
        #expect(tracker.isStale(generation: first))
        #expect(!tracker.isStale(generation: second))
        let staleSuccess = tracker.succeed(generation: first)
        let staleFailure = tracker.fail(generation: first, message: "old")
        #expect(!staleSuccess)
        #expect(!staleFailure)
        #expect(tracker.phase == .loading(.faceID))
        let succeeded = tracker.succeed(generation: second)
        #expect(succeeded)
        #expect(tracker.phase == .ready)
    }

    @Test func failureRequiresExplicitRetryAndForceReopens() {
        var tracker = PaneLoadTracker()
        let first = tracker.begin()
        let failed = tracker.fail(generation: first, message: "Face ID is needed.")
        #expect(failed)
        #expect(tracker.phase == .failed("Face ID is needed."))
        #expect(!tracker.needsLoad(hasModel: false), "a failed load waits for Try again")
        #expect(!tracker.needsLoad(hasModel: true), "a returning pane never re-prompts Face ID")
        #expect(tracker.needsLoad(hasModel: true, force: true))
        #expect(tracker.needsLoad(hasModel: false, force: true))
        let second = tracker.begin()
        #expect(tracker.phase == .loading(.faceID))
        let secondSucceeded = tracker.succeed(generation: second)
        #expect(secondSucceeded)
        #expect(tracker.needsLoad(hasModel: true, force: true), "Take control forces a fresh open")
        let third = tracker.begin()
        #expect(tracker.isStale(generation: second))
        let thirdSucceeded = tracker.succeed(generation: third)
        #expect(thirdSucceeded)
    }

    @Test func faceIDCancelDoesNotAutoReopenOnPaneReturn() {
        var tracker = PaneLoadTracker()
        let first = tracker.begin()
        tracker.advance(to: .connecting, generation: first)
        tracker.fail(generation: first, message: "Face ID is needed.")
        // Switching away and back calls needsLoad with the existing model; it
        // must stay failed until the user taps Take control or Try again.
        #expect(!tracker.needsLoad(hasModel: true))
        #expect(!tracker.needsLoad(hasModel: false))
        tracker.advance(to: .faceID, generation: first)
        #expect(tracker.phase == .failed("Face ID is needed."))
        #expect(tracker.needsLoad(hasModel: true, force: true), "Take control asks for Face ID again")
    }

    @Test func resetInvalidatesAnOpenTask() {
        var tracker = PaneLoadTracker()
        let generation = tracker.begin()
        tracker.reset()
        #expect(tracker.phase == .idle)
        #expect(tracker.isStale(generation: generation))
        #expect(tracker.generation == generation + 1)
        let stale = tracker.succeed(generation: generation)
        #expect(!stale)
    }

    @Test func chatAndTerminalTrackersAreIndependent() {
        var chat = PaneLoadTracker()
        var terminal = PaneLoadTracker()
        let chatGeneration = chat.begin()
        #expect(terminal.needsLoad(hasModel: false), "a chat load never blocks the terminal pane")
        let terminalGeneration = terminal.begin()
        // Switch back to chat while both loads are in flight.
        #expect(!chat.needsLoad(hasModel: false))
        #expect(chat.phase == .loading(.faceID))
        #expect(terminal.phase == .loading(.faceID))
        let terminalFailed = terminal.fail(generation: terminalGeneration, message: "busy")
        #expect(terminalFailed)
        #expect(terminal.phase == .failed("busy"))
        let chatSucceeded = chat.succeed(generation: chatGeneration)
        #expect(chatSucceeded)
        #expect(chat.phase == .ready)
        #expect(terminal.phase == .failed("busy"))
    }
}
