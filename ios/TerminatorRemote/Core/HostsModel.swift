import Combine
import Foundation

enum PairingProgress: Equatable {
    case connecting
    case confirm(code: String)
    case failed(String)
}

/// One notice and the computer it came from (the unified inbox).
struct InboxItem: Identifiable, Hashable {
    let host: String
    let notice: Notice

    var id: String { host + "/" + notice.id }
}

extension Pairing: Identifiable {
    var id: String { roomId }

    /// A short name for switchers and inbox rows.
    var computerName: String {
        "Computer \(roomId.prefix(6))"
    }
}

/// All paired computers, the pairing flow and the unified inbox.
@MainActor
final class HostsModel: ObservableObject {
    static let shared = HostsModel()

    @Published private(set) var hosts: [HostClient] = []
    @Published private(set) var pairingProgress: PairingProgress?
    /// A pairing link opened from outside (QR camera app, `terminator://` URL).
    @Published var openedLink: PairingLink?
    /// The computer the Terminals tab shows.
    @Published var selected: String?
    /// The app could not publish its managed policy to the shared keychain;
    /// notice text stays off in the notification extension.
    @Published private(set) var policySyncFailed = false

    private let engine: RelayEngine
    private let store: HostStore
    private var pairTask: Task<Void, Never>?
    private var watchers: [AnyCancellable] = []
    private var pushToken: String?
    private var lastPolicy: ManagedPolicy?
    private var lastPublishAt: Date?
    private var policyTask: Task<Void, Never>?
    /// Refresh while foreground well before the extension freshness limit.
    static let snapshotRefreshEvery: TimeInterval = ManagedPolicyStore.snapshotMaxAge / 2

    init(engine: RelayEngine = RelayCoreAdapter(), store: HostStore = HostStore()) {
        self.engine = engine
        self.store = store
        let policy = ManagedPolicy.load()
        lastPolicy = policy
        policySyncFailed = !ManagedPolicyStore().publish(policy)
        lastPublishAt = Date()
        for pairing in store.loadAll() { add(pairing) }
        selected = hosts.first?.id
    }

    /// Publishes the snapshot only when policy changed or the extension
    /// snapshot is near expiry, then updates streams and notice text when
    /// policy changed. Unchanged periodic checks do no keychain write.
    func syncPolicy() {
        let policy = ManagedPolicy.load()
        let changed = policy != lastPolicy
        if changed { lastPolicy = policy }
        let due = lastPublishAt.map { Date().timeIntervalSince($0) >= Self.snapshotRefreshEvery } ?? true
        if changed || due {
            policySyncFailed = !ManagedPolicyStore().publish(policy)
            lastPublishAt = Date()
        }
        if changed {
            hosts.forEach { $0.policyDidChange(policy: policy) }
        }
    }

    /// UserDefaults notifications call this: unrelated keys are ignored.
    func policyDefaultsChanged() {
        guard ManagedPolicy.load() != lastPolicy else { return }
        syncPolicy()
    }

    /// Watches for policy changes while the app stays foreground: periodic
    /// checks; UserDefaults change notifications and scene activation also
    /// call `syncPolicy()`.
    func startPolicyObservation() {
        syncPolicy()
        policyTask?.cancel()
        policyTask = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(nanoseconds: 10_000_000_000)
                guard !Task.isCancelled else { return }
                self?.syncPolicy()
            }
        }
    }

    func stopPolicyObservation() {
        policyTask?.cancel()
        policyTask = nil
    }

    func host(_ id: String?) -> HostClient? {
        hosts.first { $0.id == id }
    }

    /// Notices of every computer, newest first.
    var inbox: [InboxItem] {
        hosts.flatMap { host in host.notices.map { InboxItem(host: host.id, notice: $0) } }
            .sorted { ($0.notice.createdMs ?? 0) > ($1.notice.createdMs ?? 0) }
    }

    func connectAll() {
        hosts.forEach { $0.connect() }
    }

    func disconnectAll() {
        hosts.forEach { $0.disconnect() }
    }

    func refreshAll() async {
        for host in hosts { await host.refresh() }
    }

    /// Hex APNs token for every computer, or "" to stop pushes.
    func setPushToken(_ token: String) {
        pushToken = token
        hosts.forEach { $0.setPushToken(token) }
    }

    func forget(_ host: HostClient) {
        host.forget()
        hosts.removeAll { $0.id == host.id }
        rewatch()
        if selected == host.id { selected = hosts.first?.id }
    }

    private func add(_ pairing: Pairing) {
        hosts.removeAll { $0.id == pairing.roomId }
        let client = HostClient(pairing: pairing, engine: engine, store: store)
        if let pushToken { client.setPushToken(pushToken) }
        hosts.append(client)
        rewatch()
    }

    /// A change in any computer redraws the inbox.
    private func rewatch() {
        watchers = hosts.map { host in
            host.objectWillChange.sink { [weak self] _ in self?.objectWillChange.send() }
        }
    }

    // MARK: Pairing

    func startPairing(_ link: PairingLink, deviceName: String) {
        pairTask?.cancel()
        if let problem = ManagedPolicy.load().relayProblem(link.relayURL) {
            pairingProgress = .failed(problem)
            return
        }
        pairingProgress = .connecting
        pairTask = Task { await pair(link, deviceName: deviceName) }
    }

    func cancelPairing() {
        pairTask?.cancel()
        pairTask = nil
        pairingProgress = nil
    }

    private func pair(_ link: PairingLink, deviceName: String) async {
        let name = deviceName.isEmpty ? "iPhone" : deviceName
        var channel: SecureChannel?
        do {
            // One Secure Enclave key per computer.
            let created = try DeviceKey.create()
            let unlock = DeviceUnlock()
            let key = try await unlock.key(blob: created.blob, reason: "Pair with your computer")
            let opened = SecureChannel(
                socketURL: link.socketURL,
                roomId: link.roomId,
                session: try engine.makeSession(roomId: link.roomId, daemonFingerprint: link.daemonFingerprint)
            )
            channel = opened
            let proof = PairingProof(secret: link.secret, deviceName: name)
            let hash = try await opened.open(role: .pairing(token: link.pairingToken), signer: key, pairing: proof) {}
            pairingProgress = .confirm(code: engine.sas(roomId: link.roomId, handshakeHash: hash))
            let pushKey = try await Self.waitForApproval(opened)
            let saved = Pairing(
                relayURL: link.relayURL,
                roomId: link.roomId,
                daemonFingerprint: link.daemonFingerprint,
                deviceId: key.deviceId,
                deviceName: name,
                keyBlob: created.blob,
                pairedAt: Date()
            )
            host(saved.roomId)?.forget()
            try store.save(saved, pushKey: pushKey)
            opened.close()
            unlock.lock()
            add(saved)
            selected = saved.roomId
            pairingProgress = nil
            host(saved.roomId)?.connect()
        } catch is CancellationError {
            channel?.close()
        } catch RelayEngineError.wrongDaemon {
            channel?.close()
            pairingProgress = .failed("The computer's key does not match the QR code. This can be an attack. Nothing was paired.")
        } catch {
            channel?.close()
            pairingProgress = .failed(RemoteError.describe(error))
        }
    }

    /// Waits for `{"op":"paired","push_key":…}` (Approve on the computer).
    private static func waitForApproval(_ channel: SecureChannel) async throws -> Data {
        try await withTaskCancellationHandler {
            while true {
                let message = try IncomingMessage.decode(try await channel.receive())
                switch message.op {
                case "paired":
                    guard let key = message.pushKey.flatMap(Base64URL.decode), key.count == 32 else {
                        throw PairingFailure.badApproval
                    }
                    return key
                case "pairing_rejected":
                    throw PairingFailure.rejected
                default:
                    continue
                }
            }
        } onCancel: {
            channel.close()
        }
    }
}
