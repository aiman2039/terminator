import Foundation
import Testing
@testable import TerminatorRemote

struct ConnectDecisionTests {
    @Test func keyChangeBlocksAndNeverRetries() {
        #expect(ConnectDecision.after(RelayEngineError.wrongDaemon) == .block(.daemonKeyChanged))
    }

    @Test func removalBlocks() {
        #expect(ConnectDecision.after(ChannelError.revoked) == .block(.revoked))
        #expect(ConnectDecision.after(ChannelError.relay("unknown_device")) == .block(.revoked))
    }

    @Test func networkAndSessionFailuresRetry() {
        for error: Error in [ChannelError.peerOffline, ChannelError.relay("rate_limited"), RelayEngineError.protocolFailure("decrypt failed"), RPCError.closed, URLError(.notConnectedToInternet)] {
            guard case .retry = ConnectDecision.after(error) else {
                Issue.record("\(error) does not retry")
                continue
            }
        }
    }

    @Test func faceIdCancelLocksAndReplacedStops() {
        #expect(ConnectDecision.after(DeviceKeyError.authentication) == .locked)
        guard case .stop = ConnectDecision.after(ChannelError.replaced) else {
            Issue.record("replaced does not stop")
            return
        }
    }

    @Test func relayCloseCodesMapToErrors() {
        #expect(ChannelError.closed(code: 4001, reason: nil) == .revoked)
        #expect(ChannelError.closed(code: 0, reason: Data("revoked".utf8)) == .revoked)
        #expect(ChannelError.closed(code: 4000, reason: nil) == .replaced)
        #expect(ChannelError.closed(code: 1000, reason: Data("closed".utf8)) == nil)
    }
}

@MainActor
struct ConnectLoopTests {
    /// Runs the loop with scripted attempt results; returns the final decision,
    /// the number of attempts and the sleeps.
    private func run(_ script: [Error?]) async -> (ConnectDecision?, Int, [TimeInterval], [ConnectDecision]) {
        var attempts = 0
        var sleeps: [TimeInterval] = []
        var reports: [ConnectDecision] = []
        let result = await ConnectLoop.run(
            attempt: { online in
                let step = attempts
                attempts += 1
                guard step < script.count else { throw CancellationError() }
                if let error = script[step] { throw error }
                online()
            },
            report: { reports.append($0) },
            sleep: { sleeps.append($0) }
        )
        return (result, attempts, sleeps, reports)
    }

    @Test func retriesOfflineThenStopsAtKeyChange() async {
        let (result, attempts, sleeps, reports) = await run([ChannelError.peerOffline, ChannelError.peerOffline, RelayEngineError.wrongDaemon, nil])
        #expect(result == .block(.daemonKeyChanged))
        #expect(attempts == 3)
        #expect(sleeps.count == 2)
        #expect(reports.last == .block(.daemonKeyChanged))
    }

    @Test func keyChangeOnFirstTryNeverReconnects() async {
        let (result, attempts, sleeps, _) = await run([RelayEngineError.wrongDaemon, nil, nil])
        #expect(result == .block(.daemonKeyChanged))
        #expect(attempts == 1)
        #expect(sleeps.isEmpty)
    }

    @Test func revokedStopsTheLoop() async {
        let (result, attempts, _, _) = await run([nil, ChannelError.revoked, nil])
        #expect(result == .block(.revoked))
        #expect(attempts == 2)
    }

    @Test func onlineResetsTheBackoff() async {
        let (_, _, sleeps, _) = await run([ChannelError.peerOffline, ChannelError.peerOffline, nil, ChannelError.peerOffline])
        // 1 s, 2 s, then online resets: the next wait is 1 s again (plus up to 25% jitter).
        #expect(sleeps.count == 4)
        #expect(sleeps[1] >= 2 && sleeps[1] <= 2.5)
        #expect(sleeps[2] >= 1 && sleeps[2] <= 1.25)
    }

    @Test func blockedPairingDecodesAndOldPairingHasNoBlock() throws {
        let pairing = Pairing(
            relayURL: URL(string: "wss://relay.example.com")!,
            roomId: "AAAAAAAAAAAAAAAAAAAAAA",
            daemonFingerprint: Data(count: 32),
            deviceId: "d",
            deviceName: "iPhone",
            keyBlob: Data([1]),
            pairedAt: Date(timeIntervalSince1970: 0)
        )
        var blocked = pairing
        blocked.blocked = .daemonKeyChanged
        let decoded = try JSONDecoder().decode(Pairing.self, from: JSONEncoder().encode(blocked))
        #expect(decoded.blocked == .daemonKeyChanged)
        #expect(try JSONDecoder().decode(Pairing.self, from: JSONEncoder().encode(pairing)).blocked == nil)
    }
}
