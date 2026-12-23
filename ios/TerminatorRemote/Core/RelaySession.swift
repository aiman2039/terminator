import Foundation

// The boundary to the Rust protocol core (`crates/relay-proto`, `RelayCore.xcframework`).
// Only `RelayCoreAdapter.swift` knows the UniFFI types. Transport (WebSocket, relay
// hello, frames) stays in Swift; the Noise session and its checks stay in Rust.

/// The device identity key. `sign` may show Face ID.
protocol DeviceSigner: AnyObject {
    /// SEC1 compressed P-256 public key (33 bytes).
    var publicKey: Data { get }
    /// ECDSA P-256 SHA-256 over `message`, fixed 64-byte `r||s`.
    func sign(_ message: Data) throws -> Data
}

/// Extra input for Noise message 3 while pairing.
struct PairingProof: Equatable {
    /// `S` from the QR code; message 3 carries `mac = HMAC(S, ctx("pair", room_id, h))`.
    let secret: Data
    let deviceName: String
}

struct HandshakeResult: Equatable {
    /// Noise message 3, already encrypted, sent as one data frame body.
    let message3: Data
    /// Noise handshake hash `h` (32 bytes), for the SAS.
    let handshakeHash: Data
}

/// One `Noise_NN_25519_ChaChaPoly_SHA256` session, phone as initiator.
protocol RelaySession: AnyObject {
    /// Noise message 1 (`e`, empty payload).
    func start() throws -> Data

    /// Reads message 2, checks the daemon `pub` against the pinned fingerprint and its
    /// `bind` signature over `h`, then signs `ctx("bind", room_id, h)` with `signer` and
    /// returns message 3 (`{"pub","sig"}`, plus `"name","mac"` when `pairing` is set).
    func finish(message2: Data, signer: DeviceSigner, pairing: PairingProof?) throws -> HandshakeResult

    /// Encrypts one application message (JSON) as one transport message.
    func seal(_ plaintext: Data) throws -> Data

    /// Decrypts one transport message.
    func open(_ ciphertext: Data) throws -> Data

    /// Hashes the shown fields and signs that hash with the session, room,
    /// notice and hook event. Refuses a text that a screen cannot show in full.
    func signShownPermission(signer: DeviceSigner, shown: ShownPrompt) throws -> PromptApproval
}

enum RelayEngineError: Error, Equatable {
    /// `RelayCore.xcframework` is not linked into this build.
    case coreNotLinked
    /// The daemon key does not match the pinned fingerprint or the room id.
    /// Never retried: it can be an attack.
    case wrongDaemon
    /// Any other failure of the Noise session (bad frame, bad signature, decrypt).
    case protocolFailure(String)
}

/// Everything the app asks of the protocol core. The default methods are Swift
/// (CryptoKit) and follow docs/PHONE_RELAY.md; an implementation may replace them.
protocol RelayEngine {
    /// `room_id` from the QR code; `daemonFingerprint` = SHA-256 of the daemon's SEC1 pub.
    func makeSession(roomId: String, daemonFingerprint: Data) throws -> RelaySession

    func parsePairingLink(_ text: String) throws -> PairingLink
    func sas(roomId: String, handshakeHash: Data) -> String
    func openPush(payload: Data, pushKey: Data, roomId: String, deviceId: String) throws -> (seq: UInt64, alert: PushAlert)
}

extension RelayEngine {
    func parsePairingLink(_ text: String) throws -> PairingLink {
        try PairingLink(parsing: text)
    }

    func sas(roomId: String, handshakeHash: Data) -> String {
        SAS.code(roomId: roomId, handshakeHash: handshakeHash)
    }

    func openPush(payload: Data, pushKey: Data, roomId: String, deviceId: String) throws -> (seq: UInt64, alert: PushAlert) {
        try PushCrypto.open(payload: payload, pushKey: pushKey, roomId: roomId, deviceId: deviceId)
    }
}
