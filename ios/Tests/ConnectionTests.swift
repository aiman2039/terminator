import Foundation
import Testing
@testable import TerminatorRemote

struct HeartbeatTests {
    @Test func oneMissIsToleratedAndAReplyResetsMisses() {
        var tracker = HeartbeatTracker()
        let first = tracker.missed()
        #expect(!first)
        tracker.answered()
        let second = tracker.missed()
        #expect(!second)
        let third = tracker.missed()
        #expect(third)
    }

    @Test func channelErrorsSurviveAHeartbeatTimeout() {
        let socketError = URLError(.timedOut)
        #expect((RPCChannel.terminalError(socketError, timedOut: true) as? RPCError) == .timeout)
        #expect((RPCChannel.terminalError(RPCError.closed, timedOut: true) as? RPCError) == .timeout)
        #expect((RPCChannel.terminalError(socketError, timedOut: false) as? URLError)?.code == .timedOut)
        for error in [ChannelError.revoked, .replaced, .relay("rate_limited"), .peerOffline] {
            let mapped = RPCChannel.terminalError(error, timedOut: true)
            #expect((mapped as? ChannelError) == error)
        }
    }

    @Test func pingRequestHasTheWireShape() throws {
        let data = try AppRequest.ping.json(id: 3)
        #expect(String(data: data, encoding: .utf8) == #"{"id":3,"op":"ping"}"#)
        #expect(Capability.relayPing == "relay-ping-v1")
    }
}

struct ConnectDecisionTests {
    @Test func keyChangeIsRelayOnlyEvidenceSoItStopsWithoutBlocking() {
        // Only the relay can present another key for the room: warn and stop,
        // never persist a block (which would also delete the push secrets).
        #expect(ConnectDecision.after(RelayEngineError.wrongDaemon) == .stop(RemoteError.wrongDaemonText))
        #expect(RemoteError.wrongDaemonText.hasPrefix("Possible attack: the relay presented a different computer key"))
    }

    @Test func relayOnlyRemovalIsRecoverableAndNeverBlocks() {
        for error: Error in [ChannelError.revoked, ChannelError.relay("unknown_device")] {
            let decision = ConnectDecision.after(error)
            guard case .stop = decision else {
                Issue.record("\(error) should stop this attempt and offer recovery, got \(decision)")
                continue
            }
        }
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
        #expect(result == .stop(RemoteError.wrongDaemonText))
        #expect(attempts == 3)
        #expect(sleeps.count == 2)
        #expect(reports.last == .stop(RemoteError.wrongDaemonText))
    }

    @Test func keyChangeOnFirstTryNeverReconnects() async {
        let (result, attempts, sleeps, _) = await run([RelayEngineError.wrongDaemon, nil, nil])
        #expect(result == .stop(RemoteError.wrongDaemonText))
        #expect(attempts == 1)
        #expect(sleeps.isEmpty)
    }

    @Test func revokedStopsThisAttemptWithoutBlocking() async {
        let (result, attempts, _, _) = await run([nil, ChannelError.revoked, nil])
        guard case .stop = result else {
            Issue.record("expected stop, got \(String(describing: result))")
            return
        }
        #expect(attempts == 2)
    }

    @Test func onlineResetsTheBackoff() async {
        let (_, _, sleeps, _) = await run([ChannelError.peerOffline, ChannelError.peerOffline, nil, ChannelError.peerOffline])
        // 1 s, 2 s, then online resets: the next wait is 1 s again (plus up to 25% jitter).
        #expect(sleeps.count == 4)
        #expect(sleeps[1] >= 2 && sleeps[1] <= 2.5)
        #expect(sleeps[2] >= 1 && sleeps[2] <= 1.25)
    }

    /// Pairings blocked by older versions still decode (and stay blocked).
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
