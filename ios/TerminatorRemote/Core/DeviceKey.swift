import CryptoKit
import Foundation
import LocalAuthentication
import Security

enum DeviceKeyError: Error, Equatable {
    case noSecureEnclave
    case accessControl
    /// Face ID was cancelled or failed.
    case authentication
}

/// Secure Enclave P-256 key; every use needs Face ID (`.biometryCurrentSet`).
final class DeviceKey: DeviceSigner {
    private let key: SecureEnclave.P256.Signing.PrivateKey

    private init(_ key: SecureEnclave.P256.Signing.PrivateKey) {
        self.key = key
    }

    /// Makes a new key. Store `blob` (an encrypted handle, useless off this device).
    static func create() throws -> (key: DeviceKey, blob: Data) {
        guard SecureEnclave.isAvailable else { throw DeviceKeyError.noSecureEnclave }
        var error: Unmanaged<CFError>?
        guard let access = SecAccessControlCreateWithFlags(
            nil,
            kSecAttrAccessibleWhenUnlockedThisDeviceOnly,
            [.privateKeyUsage, .biometryCurrentSet],
            &error
        ) else { throw DeviceKeyError.accessControl }
        let key = try SecureEnclave.P256.Signing.PrivateKey(accessControl: access)
        return (DeviceKey(key), key.dataRepresentation)
    }

    /// Loads a key with an already evaluated context, so signing does not prompt again.
    static func load(blob: Data, context: LAContext) throws -> DeviceKey {
        DeviceKey(try SecureEnclave.P256.Signing.PrivateKey(dataRepresentation: blob, authenticationContext: context))
    }

    /// A key behind a new Face ID approval, never the connect approval. Each
    /// terminal or chat open uses one (`remote-terminal-v1`).
    static func freshKey(blob: Data, reason: String) async throws -> DeviceKey {
        let context = LAContext()
        do {
            try await context.evaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, localizedReason: reason)
        } catch {
            throw DeviceKeyError.authentication
        }
        return try load(blob: blob, context: context)
    }

    var publicKey: Data {
        key.publicKey.compressedRepresentation
    }

    var deviceId: String {
        RelayContext.shortId(publicKey: publicKey)
    }

    func sign(_ message: Data) throws -> Data {
        try key.signature(for: message).rawRepresentation
    }
}

/// Holds one Face ID approval for the time the app is in the foreground.
final class DeviceUnlock {
    private var context: LAContext?

    func key(blob: Data, reason: String) async throws -> DeviceKey {
        let context = try await evaluated(reason: reason)
        return try DeviceKey.load(blob: blob, context: context)
    }

    /// Call when the app leaves the foreground: the next use asks for Face ID again.
    func lock() {
        context?.invalidate()
        context = nil
    }

    private func evaluated(reason: String) async throws -> LAContext {
        if let context { return context }
        let fresh = LAContext()
        do {
            try await fresh.evaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, localizedReason: reason)
        } catch {
            throw DeviceKeyError.authentication
        }
        context = fresh
        return fresh
    }
}
