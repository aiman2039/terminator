import Foundation

enum PairingFailure: Error {
    case rejected
    case badApproval
}

/// Plain text for every error the app shows.
enum RemoteError {
    static let rateLimitedText = "Too many messages for the relay. Wait a minute."
    static let wrongDaemonText = "Possible attack: the relay presented a different computer key. Check your relay and network, then try again."
    static let updateRelayText = "Your relay limits terminal traffic. Update your relay (deploy the new relay/ code)."

    static func describe(_ error: Error) -> String {
        switch error {
        case RelayEngineError.coreNotLinked: return "The protocol core is not in this build."
        case RelayEngineError.wrongDaemon: return wrongDaemonText
        case let RelayEngineError.protocolFailure(reason): return "Secure connection failed: \(reason)."
        case ChannelError.revoked: return PairingBlock.revoked.message
        case ChannelError.replaced: return "This iPhone connected again in another session."
        case DeviceKeyError.noSecureEnclave: return "This device has no Secure Enclave."
        case DeviceKeyError.authentication, PermissionAuthError.cancelled: return "Face ID is needed."
        case PairingFailure.rejected: return "The computer did not approve this iPhone."
        case PairingFailure.badApproval: return "The computer sent a bad approval."
        case ChannelError.peerOffline: return "The computer went offline."
        case DataFrame.Failure.badFrame: return "The relay sent a bad frame."
        case DataFrame.Failure.tooLarge: return "The relay sent a frame that is too large."
        case let PolicyError.refused(message): return message
        case let ChannelError.relay(code): return relayText(code)
        case let RPCError.refused(code): return TermErrorText.text(code) ?? RemoteErrorText.text(code)
        case let RPCError.refusedMessage(_, message): return message
        case RPCError.timeout: return RemoteErrorText.text("timeout")
        case RPCError.closed: return "Not connected."
        default: return error.localizedDescription
        }
    }

    private static func relayText(_ code: String) -> String {
        switch code {
        case "unknown_device": return "This iPhone is not paired with the computer any more."
        case "pairing_closed": return "Pairing is closed on the computer. Start it again."
        case "no_room": return "The computer is not set up on this relay."
        case "rate_limited": return rateLimitedText
        default: return "Relay error: \(code)."
        }
    }
}
