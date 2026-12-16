import Foundation

/// Reconnect delay: 1 s doubling to 60 s, with up to 25% jitter added.
struct Backoff {
    static let base: TimeInterval = 1
    static let cap: TimeInterval = 60

    private(set) var attempt = 0

    mutating func next(jitter: Double = Double.random(in: 0...1)) -> TimeInterval {
        let delay = min(Self.cap, Self.base * pow(2, Double(min(attempt, 16))))
        attempt += 1
        return delay * (1 + 0.25 * max(0, min(1, jitter)))
    }

    mutating func reset() {
        attempt = 0
    }
}
