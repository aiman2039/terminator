import Foundation

enum ChannelError: Error, Equatable {
    /// The relay sent `{"t":"error","code":…}`.
    case relay(String)
    case unexpectedFrame
    /// The computer went offline; the Noise session is gone.
    case peerOffline
    /// The relay closed the socket with 4001: the computer removed this iPhone.
    case revoked
    /// The relay closed the socket with 4000: a newer socket of this iPhone took over.
    case replaced

    /// Relay close codes (`relay/src/room.ts`). `URLSessionWebSocketTask` has no case
    /// for private codes, so the reason text is checked too.
    static func closed(code: Int, reason: Data?) -> ChannelError? {
        let text = reason.map { String(decoding: $0, as: UTF8.self) }
        if code == 4001 || text == "revoked" { return .revoked }
        if code == 4000 || text == "replaced" { return .replaced }
        return nil
    }
}

enum HelloRole {
    /// Signs `ctx("auth", room_id, nonce)` with the device key.
    case device
    /// Sends `HMAC-SHA256(S, "token")`.
    case pairing(token: Data)
}

/// Relay hello plus the Noise handshake, then encrypted application messages.
actor SecureChannel {
    static let relayHelloTimeout: Duration = .seconds(15)
    static let handshakeTimeout: Duration = .seconds(15)
    private let socket: RelaySocket
    private let roomId: String
    private let session: RelaySession
    private var timeoutToken = 0
    private var timeoutFired = false

    init(socketURL: URL, roomId: String, session: RelaySession) {
        socket = RelaySocket(url: socketURL)
        self.roomId = roomId
        self.session = session
    }

    /// Starts a timer for one phase. Old timers cannot fire for a new phase.
    private func startTimeout(_ duration: Duration) -> (token: Int, timer: Task<Void, Never>) {
        timeoutToken &+= 1
        let token = timeoutToken
        timeoutFired = false
        let timer = Task { [weak self] in
            try? await Task.sleep(for: duration)
            guard !Task.isCancelled else { return }
            await self?.expireTimeout(token)
        }
        return (token, timer)
    }

    /// Ends a phase timer and returns true when that timer fired.
    private func endTimeout(_ phase: (token: Int, timer: Task<Void, Never>)) -> Bool {
        phase.timer.cancel()
        let fired = timeoutFired
        if timeoutToken == phase.token { timeoutToken &+= 1 }
        return fired
    }

    private func expireTimeout(_ token: Int) {
        guard token == timeoutToken else { return }
        timeoutFired = true
        socket.close()
    }

    /// Returns the handshake hash `h`. Calls `waiting` when the computer is offline.
    func open(
        role: HelloRole,
        signer: DeviceSigner,
        pairing: PairingProof?,
        waiting: @escaping @Sendable () async -> Void
    ) async throws -> Data {
        socket.resume()
        let helloPhase = startTimeout(Self.relayHelloTimeout)
        var peerOnline: Bool?
        do {
            guard case let .challenge(nonce) = try await nextControl() else { throw ChannelError.unexpectedFrame }
            switch role {
            case .device:
                let signature = try signer.sign(RelayContext.bytes("auth", roomId: roomId, nonce))
                try await socket.send(text: Hello.device(publicKey: signer.publicKey, signature: signature))
            case let .pairing(token):
                try await socket.send(text: Hello.pairing(token: token))
            }
            switch try await nextControl() {
            case let .ok(online):
                peerOnline = online
            case let .error(code):
                throw ChannelError.relay(code)
            case .challenge:
                throw ChannelError.unexpectedFrame
            }
        } catch {
            let fired = endTimeout(helloPhase)
            if fired { throw RPCError.timeout }
            throw error
        }
        if endTimeout(helloPhase) { throw RPCError.timeout }
        guard let peerOnline else { throw ChannelError.unexpectedFrame }
        if !peerOnline {
            await waiting()
            try await waitForPeer()
        }

        let handshakePhase = startTimeout(Self.handshakeTimeout)
        var hash: Data?
        do {
            try await sendFrame(session.start())
            let result = try session.finish(message2: try await nextData(), signer: signer, pairing: pairing)
            try await sendFrame(result.message3)
            hash = result.handshakeHash
        } catch {
            let fired = endTimeout(handshakePhase)
            if fired { throw RPCError.timeout }
            throw error
        }
        if endTimeout(handshakePhase) { throw RPCError.timeout }
        guard let hash else { throw RPCError.closed }
        return hash
    }

    func send(_ plaintext: Data) async throws {
        try await sendFrame(session.seal(plaintext))
    }

    /// The next decrypted application message.
    func receive() async throws -> Data {
        try session.open(try await nextData())
    }

    func signShownPermission(signer: DeviceSigner, shown: ShownPrompt) throws -> PromptApproval {
        try session.signShownPermission(signer: signer, shown: shown)
    }

    nonisolated func close() {
        socket.close()
    }

    private func sendFrame(_ body: Data) async throws {
        try await socket.send(binary: DataFrame.encode(body: body))
    }

    private func nextControl() async throws -> ControlFrame {
        guard case let .text(text) = try await socket.receive() else { throw ChannelError.unexpectedFrame }
        return try ControlFrame.decode(text)
    }

    private func nextData() async throws -> Data {
        while true {
            switch try await socket.receive() {
            case let .text(text):
                if case let .error(code)? = try? ControlFrame.decode(text) { throw ChannelError.relay(code) }
            case let .binary(frame):
                switch try DataFrame.decode(frame) {
                case let .data(_, body): return body
                case .peerState(online: false): throw ChannelError.peerOffline
                case .peerState(online: true): continue
                }
            }
        }
    }

    private func waitForPeer() async throws {
        while true {
            switch try await socket.receive() {
            case let .text(text):
                if case let .error(code)? = try? ControlFrame.decode(text) { throw ChannelError.relay(code) }
            case let .binary(frame):
                if case .peerState(online: true) = try DataFrame.decode(frame) { return }
            }
        }
    }
}
