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

/// When a terminal without a chat asks the computer whether an agent chat
/// started. An agent start always prints, so an idle shell sends nothing;
/// the checks go on for a while because the agent's hook reports later.
/// Output that does not stop (a log, a build) is checked only slowly.
struct ChatWatch: Equatable {
    static let interval: Duration = .seconds(2)
    /// The checks go on for this long after the last output. Output after a
    /// longer pause is a new burst.
    static let settle: TimeInterval = 15
    /// The start of a burst is checked at every `interval`, the rest of it
    /// only every `slowInterval`.
    static let fastPeriod: TimeInterval = 30
    static let slowInterval: TimeInterval = 20

    private var lastOffset: UInt64?
    private var burstStart: Date?
    private var lastOutput: Date?
    private var lastCheck: Date?

    /// `offset` is the terminal's output offset, nil while it is not open.
    mutating func shouldCheck(offset: UInt64?, now: Date) -> Bool {
        if lastOutput == nil || offset != lastOffset {
            if lastOutput.map({ now.timeIntervalSince($0) >= Self.settle }) ?? true { burstStart = now }
            lastOutput = now
        }
        lastOffset = offset
        guard let burstStart, let lastOutput else { return false }
        if let lastCheck {
            // The last check comes after `settle`, also at the slow pace.
            if lastCheck.timeIntervalSince(lastOutput) >= Self.settle { return false }
            let fast = now.timeIntervalSince(burstStart) < Self.fastPeriod
            if !fast, now.timeIntervalSince(lastCheck) < Self.slowInterval { return false }
        }
        lastCheck = now
        return true
    }
}
