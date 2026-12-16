import Foundation

// The only file that touches the UniFFI bindings of `crates/relay-proto`.
//
// Expected Rust API (feature `uniffi`), Swift names after UniFFI generation:
//
//   callback interface NoiseSigner { fn public_key() -> Vec<u8>; fn sign(message: Vec<u8>) -> Result<Vec<u8>, NoiseError> }
//   record NoisePairing { secret: Vec<u8>, device_name: String }
//   record NoiseHandshake { message3: Vec<u8>, handshake_hash: Vec<u8> }
//   object NoiseSession {
//       constructor new(room_id: String, daemon_fingerprint: Vec<u8>) -> Result<NoiseSession, NoiseError>
//       fn start() -> Result<Vec<u8>, NoiseError>
//       fn finish(message2: Vec<u8>, signer: NoiseSigner, pairing: Option<NoisePairing>) -> Result<NoiseHandshake, NoiseError>
//       fn seal(plaintext: Vec<u8>) -> Result<Vec<u8>, NoiseError>
//       fn open(ciphertext: Vec<u8>) -> Result<Vec<u8>, NoiseError>
//   }
//
// Without `RelayCore.xcframework` the app builds and every connection fails with
// `RelayEngineError.coreNotLinked`.

#if canImport(RelayCore)
import RelayCore

final class RelayCoreAdapter: RelayEngine {
    func makeSession(roomId: String, daemonFingerprint: Data) throws -> RelaySession {
        // TODO(uniffi): match the generated constructor name.
        UniffiSession(try NoiseSession(roomId: roomId, daemonFingerprint: daemonFingerprint))
    }
}

private final class UniffiSession: RelaySession {
    private let inner: NoiseSession

    init(_ inner: NoiseSession) {
        self.inner = inner
    }

    func start() throws -> Data {
        try inner.start()
    }

    func finish(message2: Data, signer: DeviceSigner, pairing: PairingProof?) throws -> HandshakeResult {
        // TODO(uniffi): match the generated record and callback names.
        let proof = pairing.map { NoisePairing(secret: $0.secret, deviceName: $0.deviceName) }
        let out = try inner.finish(message2: message2, signer: SignerBridge(signer), pairing: proof)
        return HandshakeResult(message3: out.message3, handshakeHash: out.handshakeHash)
    }

    func seal(_ plaintext: Data) throws -> Data {
        try inner.seal(plaintext: plaintext)
    }

    func open(_ ciphertext: Data) throws -> Data {
        try inner.open(ciphertext: ciphertext)
    }
}

/// Lets Rust call back into the Secure Enclave key.
private final class SignerBridge: NoiseSigner {
    private let signer: DeviceSigner

    init(_ signer: DeviceSigner) {
        self.signer = signer
    }

    func publicKey() -> Data {
        signer.publicKey
    }

    func sign(message: Data) throws -> Data {
        // TODO(uniffi): map Swift errors to the generated `NoiseError` case if the
        // binding requires it.
        try signer.sign(message)
    }
}

#else

final class RelayCoreAdapter: RelayEngine {
    func makeSession(roomId: String, daemonFingerprint: Data) throws -> RelaySession {
        throw RelayEngineError.coreNotLinked
    }
}

#endif
