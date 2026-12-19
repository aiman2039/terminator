import Foundation

/// The step of a Face ID-gated open that is running.
enum LoadStage: Equatable {
    case faceID
    case connecting
}

/// Per-pane state of a session screen. Chat and Terminal each have their
/// own tracker so a switch never waits on the other pane's load.
enum PanePhase: Equatable {
    case idle
    case loading(LoadStage)
    case ready
    case failed(String)

    var isLoading: Bool {
        if case .loading = self { return true }
        return false
    }

    var loadStage: LoadStage? {
        if case let .loading(stage) = self { return stage }
        return nil
    }
}

/// Generation-guarded load state for one pane. An old result (after a new
/// load started or after close) must be discarded and its stream closed.
struct PaneLoadTracker: Equatable {
    private(set) var phase: PanePhase = .idle
    private(set) var generation = 0

    var isLoading: Bool { phase.isLoading }

    /// A pane with a ready or in-flight load is reused. A missing model on an
    /// idle or ready tracker must load; after a failure only an explicit
    /// `force` (Try again / Take control) starts another Face ID prompt.
    func needsLoad(hasModel: Bool, force: Bool = false) -> Bool {
        if force { return true }
        if isLoading { return false }
        switch phase {
        case .failed:
            return false
        case .ready:
            return !hasModel
        case .idle:
            return !hasModel
        case .loading:
            return false
        }
    }

    mutating func begin() -> Int {
        generation += 1
        phase = .loading(.faceID)
        return generation
    }

    mutating func advance(to stage: LoadStage, generation: Int) {
        guard generation == self.generation, phase.isLoading else { return }
        phase = .loading(stage)
    }

    @discardableResult
    mutating func succeed(generation: Int) -> Bool {
        guard generation == self.generation else { return false }
        phase = .ready
        return true
    }

    @discardableResult
    mutating func fail(generation: Int, message: String) -> Bool {
        guard generation == self.generation else { return false }
        phase = .failed(message)
        return true
    }

    /// A result from an older load: close it, never show it.
    func isStale(generation: Int) -> Bool {
        generation != self.generation
    }

    mutating func reset() {
        generation += 1
        phase = .idle
    }
}
