import Foundation

/// Why a pairing stopped for good. Only Forget pairing leaves this state.
///
/// No current code path saves a block: both cases come only from pairings
/// saved by older versions. Those versions also deleted the push secrets, so a
/// stored block is still honoured (Forget, then pair again restores alerts).
enum PairingBlock: String, Codable, Equatable {
    /// Saved by older versions when the handshake presented another computer
    /// key. Only the relay can cause that (see `ConnectDecision.after`).
    case daemonKeyChanged
    /// Saved by older versions for relay close 4001 or `unknown_device`.
    case revoked

    var title: String {
        switch self {
        case .daemonKeyChanged: return "The computer's key changed"
        case .revoked: return "This iPhone was removed"
        }
    }

    var message: String {
        switch self {
        case .daemonKeyChanged:
            return "The computer's key changed. This can be an attack. Pair again only if you reset Terminator on that computer."
        case .revoked:
            return "This iPhone was removed on the computer. Forget the pairing, then pair again if you want to use it."
        }
    }
}

/// What the connect loop does after one failed connection.
enum ConnectDecision: Equatable {
    /// Wait (backoff), then connect again. The text is shown meanwhile.
    case retry(String)
    /// Stop until the user or the next foreground starts the loop again.
    case stop(String)
    /// Face ID was cancelled; wait for the user.
    case locked

    static func after(_ error: Error) -> ConnectDecision {
        switch error {
        case RelayEngineError.wrongDaemon:
            // The room id is SHA-256(daemon key)[..16] and the core checks
            // both fingerprint and room, so the real computer can never show
            // another key for this room. Only the relay (running its own
            // Noise_NN handshake) can: relay-only evidence, like 4001 below.
            // Stop and warn, but never persist a block or delete push secrets.
            return .stop(RemoteError.describe(error))
        case ChannelError.revoked, ChannelError.relay("unknown_device"):
            // The relay is not the daemon: an unsigned 4001/unknown_device
            // can be forged. Stop this attempt and offer recovery on the
            // next foreground or retry; never persist a block or delete the
            // push secrets on relay-only evidence.
            return .stop(RemoteError.describe(error))
        case DeviceKeyError.authentication:
            return .locked
        case RelayEngineError.coreNotLinked, DeviceKeyError.noSecureEnclave:
            return .stop(RemoteError.describe(error))
        case ChannelError.replaced:
            // Another connection of this iPhone took over; do not fight it.
            return .stop(RemoteError.describe(error))
        case PolicyError.refused:
            // Managed policy refuses this relay; retrying cannot help.
            return .stop(RemoteError.describe(error))
        default:
            return .retry(RemoteError.describe(error))
        }
    }
}

/// The reconnect loop without UI: tries `attempt` until a decision other than
/// `retry`, sleeping with backoff between tries. `attempt` calls its argument
/// once the session is online, which resets the backoff.
enum ConnectLoop {
    @MainActor
    static func run(
        attempt: (_ online: () -> Void) async throws -> Void,
        report: (ConnectDecision) -> Void,
        sleep: (TimeInterval) async throws -> Void
    ) async -> ConnectDecision? {
        var backoff = Backoff()
        while !Task.isCancelled {
            do {
                try await attempt { backoff.reset() }
            } catch is CancellationError {
                return nil
            } catch {
                if Task.isCancelled { return nil }
                let decision = ConnectDecision.after(error)
                report(decision)
                guard case .retry = decision else { return decision }
            }
            do {
                try await sleep(backoff.next())
            } catch {
                return nil
            }
        }
        return nil
    }
}
