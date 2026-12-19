import Foundation

/// Why a pairing stopped for good. Only Forget pairing leaves this state.
enum PairingBlock: String, Codable, Equatable {
    /// The computer's key does not match the pinned key: this can be an attack.
    case daemonKeyChanged
    /// Saved by older versions for relay close 4001 or `unknown_device`;
    /// kept only to decode old pairings. New relay refusals are recoverable.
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
    /// Stop for good and save the block with the pairing.
    case block(PairingBlock)

    static func after(_ error: Error) -> ConnectDecision {
        switch error {
        case RelayEngineError.wrongDaemon:
            return .block(.daemonKeyChanged)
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
