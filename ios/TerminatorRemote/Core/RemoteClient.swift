import Combine
import Foundation

enum LinkStatus: Equatable {
    case idle
    case connecting
    case waitingForComputer
    case online
    case offline(String)
    /// Face ID was cancelled; reconnect waits for the user.
    case locked
}

enum PairingProgress: Equatable {
    case connecting
    case confirm(code: String)
    case failed(String)
}

/// App state: pairing, the live connection to the computer, and notices.
@MainActor
final class RemoteClient: ObservableObject {
    static let shared = RemoteClient()

    @Published private(set) var pairing: Pairing?
    @Published private(set) var status: LinkStatus = .idle
    @Published private(set) var notices: [Notice] = []
    /// Capabilities the computer sent with its notices.
    @Published private(set) var capabilities: Set<String> = []
    @Published private(set) var pairingProgress: PairingProgress?
    /// A pairing link opened from outside (QR camera app, `terminator://` URL).
    @Published var openedLink: PairingLink?

    private let engine: RelayEngine
    private let store: PairingStore
    private let unlock = DeviceUnlock()
    private var runTask: Task<Void, Never>?
    private var runGeneration = 0
    private var pairTask: Task<Void, Never>?
    private var rpc: RPCChannel?
    private var pushToken: String?
    private var pushTokenSent = false

    init(engine: RelayEngine = RelayCoreAdapter(), store: PairingStore = PairingStore()) {
        self.engine = engine
        self.store = store
        pairing = store.load()
    }

    // MARK: Connection

    /// Starts the connect loop (one Face ID per foreground session).
    func connect() {
        guard let pairing, pairing.blocked == nil, runTask == nil else { return }
        runGeneration += 1
        let generation = runGeneration
        runTask = Task {
            await runLoop()
            if generation == runGeneration { runTask = nil }
        }
    }

    /// Called when the app leaves the foreground.
    func disconnect() {
        runTask?.cancel()
        runTask = nil
        let current = rpc
        rpc = nil
        Task { await current?.shutdown() }
        unlock.lock()
        if pairing != nil { status = .idle }
    }

    private func runLoop() async {
        let decision = await ConnectLoop.run(
            attempt: { online in
                guard let pairing, pairing.blocked == nil else { throw CancellationError() }
                status = .connecting
                defer {
                    rpc = nil
                    pushTokenSent = false
                }
                try await session(pairing, online: online)
            },
            report: { decision in
                switch decision {
                case let .retry(text), let .stop(text): status = .offline(text)
                case .locked: status = .locked
                case .block: status = .idle
                }
            },
            sleep: { try await Task.sleep(for: .seconds($0)) }
        )
        if case let .block(reason) = decision { block(reason) }
    }

    /// Stops for good: the pairing keeps the block until Forget pairing.
    private func block(_ reason: PairingBlock) {
        guard var current = pairing else { return }
        current.blocked = reason
        try? store.block(current)
        pairing = current
        notices = []
        unlock.lock()
    }

    private func session(_ pairing: Pairing, online: () -> Void) async throws {
        // The room id is the start of the pinned fingerprint; anything else is a key change.
        guard PairingLink.roomMatches(pairing.roomId, fingerprint: pairing.daemonFingerprint) else {
            throw RelayEngineError.wrongDaemon
        }
        let key = try await unlock.key(blob: pairing.keyBlob, reason: "Connect to your computer")
        let channel = SecureChannel(
            socketURL: pairing.socketURL,
            roomId: pairing.roomId,
            session: try engine.makeSession(roomId: pairing.roomId, daemonFingerprint: pairing.daemonFingerprint)
        )
        _ = try await withTaskCancellationHandler {
            try await channel.open(role: .device, signer: key, pairing: nil) { [weak self] in
                await self?.setStatus(.waitingForComputer)
            }
        } onCancel: {
            channel.close()
        }
        let rpc = RPCChannel(channel)
        self.rpc = rpc
        status = .online
        online()
        Task {
            await refresh()
            await sendPushTokenIfNeeded()
        }
        try await withTaskCancellationHandler {
            try await rpc.run { [weak self] items, capabilities in
                await self?.setNotices(items, capabilities: capabilities)
            }
        } onCancel: {
            Task { await rpc.shutdown() }
        }
    }

    private func setStatus(_ value: LinkStatus) {
        status = value
    }

    private func setNotices(_ items: [Notice], capabilities: [String]?) {
        notices = items
        self.capabilities = Set(capabilities ?? [])
    }

    // MARK: Operations

    func refresh() async {
        guard let rpc, let reply = try? await rpc.call(.list), let items = reply.items else { return }
        setNotices(items, capabilities: reply.capabilities)
    }

    /// The computer offers Allow once / Deny for this notice now.
    func canAnswer(_ notice: Notice) -> Bool {
        PermissionGate.offers(notice, capabilities: capabilities)
    }

    /// Face ID, then Allow once or Deny. Throws `RPCError.refused("stale")`
    /// when the request closed on the computer; nothing was sent then.
    func answer(_ notice: Notice, _ choice: PermissionChoice) async throws {
        guard canAnswer(notice), let request = choice.request(for: notice) else {
            throw RPCError.refused("stale")
        }
        try await PermissionAuth.confirm(choice)
        defer { Task { await refresh() } }
        _ = try await call(request)
    }

    func peek(_ notice: Notice) async throws -> String {
        try await call(.peek(notice: notice.id)).screen ?? ""
    }

    /// Typed on the computer without Enter.
    func reply(_ notice: Notice, text: String) async throws {
        _ = try await call(.reply(notice: notice.id, state: notice.state, text: ReplyText.sanitize(text)))
        await refresh()
    }

    func dismiss(_ notice: Notice) async throws {
        _ = try await call(.dismiss(notice: notice.id))
        notices.removeAll { $0.id == notice.id }
    }

    func snooze(_ notice: Notice) async throws {
        _ = try await call(.snooze(notice: notice.id, minutes: 15))
        notices.removeAll { $0.id == notice.id }
    }

    private func call(_ request: AppRequest) async throws -> IncomingMessage {
        guard let rpc else { throw RPCError.closed }
        return try await rpc.call(request)
    }

    // MARK: Push

    /// Hex APNs token, or "" to stop pushes.
    func setPushToken(_ token: String) {
        pushToken = token
        pushTokenSent = false
        Task { await sendPushTokenIfNeeded() }
    }

    private func sendPushTokenIfNeeded() async {
        guard let token = pushToken, !pushTokenSent, let rpc else { return }
        if (try? await rpc.call(.apns(token: token))) != nil { pushTokenSent = true }
    }

    // MARK: Pairing

    func startPairing(_ link: PairingLink, deviceName: String) {
        pairTask?.cancel()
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
            let pushKey = try await waitForApproval(opened)
            let saved = Pairing(
                relayURL: link.relayURL,
                roomId: link.roomId,
                daemonFingerprint: link.daemonFingerprint,
                deviceId: key.deviceId,
                deviceName: name,
                keyBlob: created.blob,
                pairedAt: Date()
            )
            try store.save(saved, pushKey: pushKey)
            opened.close()
            unlock.lock()
            pairing = saved
            pairingProgress = nil
            connect()
        } catch is CancellationError {
            channel?.close()
        } catch RelayEngineError.wrongDaemon {
            channel?.close()
            pairingProgress = .failed("The computer's key does not match the QR code. This can be an attack. Nothing was paired.")
        } catch {
            channel?.close()
            pairingProgress = .failed(Self.describe(error))
        }
    }

    /// Waits for `{"op":"paired","push_key":…}` (Approve on the computer).
    private func waitForApproval(_ channel: SecureChannel) async throws -> Data {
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

    /// Deletes the pairing on this iPhone. Revoke it on the computer too.
    func forget() {
        disconnect()
        store.forget()
        pairing = nil
        notices = []
        status = .idle
    }

    // MARK: Errors

    enum PairingFailure: Error {
        case rejected
        case badApproval
    }

    nonisolated static func describe(_ error: Error) -> String {
        switch error {
        case RelayEngineError.coreNotLinked: return "The protocol core is not in this build."
        case RelayEngineError.wrongDaemon: return PairingBlock.daemonKeyChanged.message
        case let RelayEngineError.protocolFailure(reason): return "Secure connection failed: \(reason)."
        case ChannelError.revoked: return PairingBlock.revoked.message
        case ChannelError.replaced: return "This iPhone connected again in another session."
        case DeviceKeyError.noSecureEnclave: return "This device has no Secure Enclave."
        case DeviceKeyError.authentication, PermissionAuthError.cancelled: return "Face ID is needed."
        case PairingFailure.rejected: return "The computer did not approve this iPhone."
        case PairingFailure.badApproval: return "The computer sent a bad approval."
        case ChannelError.peerOffline: return "The computer went offline."
        case let ChannelError.relay(code): return relayText(code)
        case let RPCError.refused(code): return RemoteErrorText.text(code)
        case RPCError.timeout: return RemoteErrorText.text("timeout")
        case RPCError.closed: return "Not connected."
        default: return error.localizedDescription
        }
    }

    private nonisolated static func relayText(_ code: String) -> String {
        switch code {
        case "unknown_device": return "This iPhone is not paired with the computer any more."
        case "pairing_closed": return "Pairing is closed on the computer. Start it again."
        case "no_room": return "The computer is not set up on this relay."
        case "rate_limited": return "Too many attempts. Wait a minute."
        default: return "Relay error: \(code)."
        }
    }
}
