import Foundation

/// Text control frames from the relay.
enum ControlFrame: Equatable {
    case challenge(nonce: Data)
    case ok(peerOnline: Bool)
    case error(code: String)

    enum Failure: Error, Equatable {
        case badFrame
    }

    private struct Raw: Decodable {
        let t: String
        let nonce: String?
        let peer_online: Bool?
        let code: String?
    }

    static func decode(_ text: String) throws -> ControlFrame {
        guard let raw = try? JSONDecoder().decode(Raw.self, from: Data(text.utf8)) else { throw Failure.badFrame }
        switch raw.t {
        case "challenge":
            guard let nonce = raw.nonce.flatMap(Base64URL.decode), nonce.count == 32 else { throw Failure.badFrame }
            return .challenge(nonce: nonce)
        case "ok":
            return .ok(peerOnline: raw.peer_online ?? false)
        case "error":
            return .error(code: raw.code ?? "unknown")
        default:
            throw Failure.badFrame
        }
    }
}

/// Client hello frames.
enum Hello {
    private struct Device: Encodable {
        let t = "hello"
        let role = "device"
        let pub: String
        let sig: String
    }

    private struct Pairing: Encodable {
        let t = "hello"
        let role = "pairing"
        let token: String
    }

    static func device(publicKey: Data, signature: Data) throws -> String {
        try text(Device(pub: Base64URL.encode(publicKey), sig: Base64URL.encode(signature)))
    }

    static func pairing(token: Data) throws -> String {
        try text(Pairing(token: Base64URL.encode(token)))
    }

    private static func text<T: Encodable>(_ value: T) throws -> String {
        String(decoding: try JSONEncoder().encode(value), as: UTF8.self)
    }
}

/// Binary frames: `kind (1) || peer (16) || body`.
enum DataFrame: Equatable {
    case data(peer: Data, body: Data)
    case peerState(online: Bool)

    enum Failure: Error, Equatable {
        case badFrame
        case tooLarge
    }

    static let maxFrame = 64 * 1024
    static let peerLength = 16
    /// The relay's `peer` for the daemon in frames to a phone (`DAEMON_PEER`, 16 zero bytes).
    static let daemonPeer = Data(repeating: 0, count: peerLength)

    static func decode(_ frame: Data) throws -> DataFrame {
        guard frame.count >= 1 + peerLength else { throw Failure.badFrame }
        guard frame.count <= maxFrame else { throw Failure.tooLarge }
        let bytes = [UInt8](frame)
        let peer = Data(bytes[1...peerLength])
        let body = Data(bytes[(1 + peerLength)...])
        switch bytes[0] {
        case 1:
            // From the daemon, `peer` is the target device or pairing session,
            // not the daemon's own id (`docs/PHONE_RELAY.md`).
            return .data(peer: peer, body: body)
        case 2:
            guard body.count == 1, body[0] <= 1 else { throw Failure.badFrame }
            // A phone only hears about the daemon.
            guard peer == daemonPeer else { throw Failure.badFrame }
            return .peerState(online: body[0] == 1)
        default:
            throw Failure.badFrame
        }
    }

    /// A data frame from the phone. The relay replaces `peer` with the sender's id.
    static func encode(body: Data) throws -> Data {
        var frame = Data([1])
        frame.append(Data(repeating: 0, count: peerLength))
        frame.append(body)
        guard frame.count <= maxFrame else { throw Failure.tooLarge }
        return frame
    }
}
