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

/// Holds one Face ID approval. Locks on deinit, explicit lock and, when set,
/// after an idle timeout.
@MainActor
final class DeviceUnlock {
    /// The app's one approval: asked on the first connect or open after the
    /// app comes to the foreground, kept until it goes to the background.
    static let app = DeviceUnlock(idleTimeout: nil)

    private let idleTimeout: Duration?
    private var context: LAContext?
    private var pending: Task<LAContext, Error>?
    private var idleTask: Task<Void, Never>?
    /// Bumped by every lock, so an approval that finishes after a lock is dropped.
    private var epoch = 0

    init(idleTimeout: Duration? = .seconds(300)) {
        self.idleTimeout = idleTimeout
    }

    deinit {
        idleTask?.cancel()
        context?.invalidate()
    }

    func key(blob: Data, reason: String) async throws -> DeviceKey {
        let context = try await evaluated(reason: reason)
        return try DeviceKey.load(blob: blob, context: context)
    }

    /// True while an approval is held.
    var isApproved: Bool { context != nil }

    /// Gets the approval without loading a key (the lock screen); a held or
    /// running approval is shared.
    func approve(reason: String) async throws {
        _ = try await evaluated(reason: reason)
    }

    /// Call when the app leaves the foreground or the approval idles out.
    func lock() {
        epoch &+= 1
        pending = nil
        idleTask?.cancel()
        idleTask = nil
        context?.invalidate()
        context = nil
    }

    private func evaluated(reason: String) async throws -> LAContext {
        if let context {
            restartIdle()
            return context
        }
        let started = epoch
        // Opens that overlap share one prompt; a lock during it fails them all.
        if let pending {
            let shared = try await pending.value
            guard epoch == started else { throw DeviceKeyError.authentication }
            return shared
        }
        let task = Task<LAContext, Error> {
            let fresh = LAContext()
            do {
                try await fresh.evaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, localizedReason: reason)
            } catch {
                throw DeviceKeyError.authentication
            }
            return fresh
        }
        pending = task
        let fresh: LAContext
        do {
            fresh = try await task.value
        } catch {
            if pending == task { pending = nil }
            throw error
        }
        // A lock during the prompt wins: this approval is not kept.
        guard epoch == started, pending == task else {
            fresh.invalidate()
            throw DeviceKeyError.authentication
        }
        pending = nil
        context = fresh
        restartIdle()
        return fresh
    }

    private func restartIdle() {
        idleTask?.cancel()
        guard let timeout = idleTimeout else { return }
        idleTask = Task { [weak self] in
            try? await Task.sleep(for: timeout)
            guard !Task.isCancelled else { return }
            self?.lock()
        }
    }
}
