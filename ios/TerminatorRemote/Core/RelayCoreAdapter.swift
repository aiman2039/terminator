import Foundation

// The only file that touches the UniFFI bindings of `crates/relay-proto`.
//
// `cargo xtask ios-core` writes `ios/RelayCoreGenerated/terminator_relay_proto.swift`
// (compiled into the app target) and `ios/RelayCore.xcframework`, whose headers give
// the C module `terminator_relay_protoFFI`. Generated API used here:
//
//   protocol NoiseSigner { func publicKey() -> Data; func sign(message: Data) throws -> Data }
//   class NoiseSession(roomId:daemonFingerprint:) with start(), finish(message2:signer:pairing:),
//       seal(plaintext:), open(ciphertext:), signShownPermission(signer:shown:)
//   struct NoisePairing(secret:deviceName:), struct NoiseHandshake(message3:handshakeHash:)
//   struct ShownPermission(notice:eventSeq:tool:fields:), struct PermissionField(name:value:)
//   enum NoiseError { Signer(reason:), WrongDaemon, BadSignature, Decrypt, TooLarge,
//       State(reason:), Protocol(reason:) }
//
// Without the core, the app builds and every connection fails with
// `RelayEngineError.coreNotLinked`.

#if canImport(terminator_relay_protoFFI)
import terminator_relay_protoFFI

final class RelayCoreAdapter: RelayEngine {
    func makeSession(roomId: String, daemonFingerprint: Data) throws -> RelaySession {
        UniffiSession(NoiseSession(roomId: roomId, daemonFingerprint: daemonFingerprint))
    }
}

private final class UniffiSession: RelaySession {
    private let inner: NoiseSession

    init(_ inner: NoiseSession) {
        self.inner = inner
    }

    func start() throws -> Data {
        try mapped { try inner.start() }
    }

    func finish(message2: Data, signer: DeviceSigner, pairing: PairingProof?) throws -> HandshakeResult {
        let bridge = SignerBridge(signer)
        let proof = pairing.map { NoisePairing(secret: $0.secret, deviceName: $0.deviceName) }
        do {
            let out = try inner.finish(message2: message2, signer: bridge, pairing: proof)
            return HandshakeResult(message3: out.message3, handshakeHash: out.handshakeHash)
        } catch NoiseError.Signer {
            // Give the caller the Swift error (for example Face ID cancelled).
            throw bridge.failure ?? RelayEngineError.protocolFailure("signer")
        } catch let error as NoiseError {
            throw Self.map(error)
        }
    }

    func seal(_ plaintext: Data) throws -> Data {
        try mapped { try inner.seal(plaintext: plaintext) }
    }

    func open(_ ciphertext: Data) throws -> Data {
        try mapped { try inner.open(ciphertext: ciphertext) }
    }

    func signShownPermission(signer: DeviceSigner, shown: ShownPrompt) throws -> PromptApproval {
        let bridge = SignerBridge(signer)
        let permission = ShownPermission(
            notice: shown.notice,
            eventSeq: shown.details.eventSeq,
            tool: shown.details.tool,
            fields: shown.details.fields.map { PermissionField(name: $0.name, value: $0.value) }
        )
        do {
            let answer = try inner.signShownPermission(signer: bridge, shown: permission)
            return PromptApproval(auth: answer.auth, details: answer.details)
        } catch NoiseError.Signer {
            throw bridge.failure ?? RelayEngineError.protocolFailure("signer")
        } catch let error as NoiseError {
            throw Self.map(error)
        }
    }

    private func mapped<T>(_ body: () throws -> T) throws -> T {
        do {
            return try body()
        } catch let error as NoiseError {
            throw Self.map(error)
        }
    }

    static func map(_ error: NoiseError) -> RelayEngineError {
        switch error {
        case .WrongDaemon: return .wrongDaemon
        case .BadSignature: return .protocolFailure("bad signature")
        case .Decrypt: return .protocolFailure("decrypt failed")
        case .TooLarge: return .protocolFailure("message too large")
        case let .Signer(reason): return .protocolFailure("signer: \(reason)")
        case let .State(reason): return .protocolFailure("state: \(reason)")
        case let .Protocol(reason): return .protocolFailure(reason)
        }
    }
}

/// Lets Rust call back into the Secure Enclave key. Rust calls it synchronously
/// inside `finish` and `signShownPermission`; the lock only guards `failure`.
private final class SignerBridge: NoiseSigner, @unchecked Sendable {
    private let signer: DeviceSigner
    private let lock = NSLock()
    private var stored: Error?

    init(_ signer: DeviceSigner) {
        self.signer = signer
    }

    var failure: Error? {
        lock.withLock { stored }
    }

    func publicKey() -> Data {
        signer.publicKey
    }

    func sign(message: Data) throws -> Data {
        do {
            return try signer.sign(message)
        } catch {
            lock.withLock { stored = error }
            throw NoiseError.Signer(reason: String(describing: error))
        }
    }
}

#else

final class RelayCoreAdapter: RelayEngine {
    func makeSession(roomId: String, daemonFingerprint: Data) throws -> RelaySession {
        throw RelayEngineError.coreNotLinked
    }
}

#endif
