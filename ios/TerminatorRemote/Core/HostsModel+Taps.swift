import Foundation

/// Notification taps, session and notice links, and Open chat. A target waits
/// for the app lock, then for its computer; only the newest one is kept.
extension HostsModel {
    nonisolated static let tapPoll: Duration = .milliseconds(100)

    /// A notification tap: routes by ids only and never reads the alert title
    /// or body. A tap without a notice id (for example when the extension did
    /// not decrypt it) opens Now with a neutral message.
    func handleNotificationTap(userInfo: [AnyHashable: Any]) {
        switch PushTapRoute(userInfo: userInfo) {
        case let .swarm(route): open(TapTarget(hostId: route.hostId, kind: .swarm(route)))
        case let .session(hostId, sessionId): open(TapTarget(hostId: hostId, kind: .session(sessionId)))
        case nil:
            guard let tap = NoticeTap(userInfo: userInfo) else {
                cancelOpening()
                showInboxNotice(Self.fallbackNoticeMessage)
                return
            }
            open(TapTarget(hostId: tap.hostId, kind: .notice(tap.noticeId)))
        }
    }

    /// Opens a target, and replaces one that still waits.
    func open(_ target: TapTarget) {
        cancelOpening()
        inboxNotice = nil
        tapTask = Task { [weak self] in await self?.run(target) }
    }

    /// Cancel on the opening screen, a newer target, or a forgotten computer.
    func cancelOpening() {
        tapTask?.cancel()
        tapTask = nil
        opening = nil
        pendingTap = nil
        pendingSession = nil
        pendingSwarmRoute = nil
    }

    private func run(_ target: TapTarget) async {
        // Nothing shows and nothing connects before the unlock.
        guard await wait(until: { !self.tapsHeld }) else { return }
        guard let host = host(target.hostId) else {
            if target.opensNotice {
                showInboxNotice(Self.fallbackNoticeMessage)
            } else {
                routeError = "This notification is for a computer that is not paired with this iPhone."
            }
            return
        }
        if let block = host.pairing.blocked {
            if target.opensNotice {
                showInboxNotice(Self.fallbackNoticeMessage)
            } else {
                routeError = block.message
            }
            return
        }
        switch target.kind {
        case let .swarm(route):
            selected = host.id
            host.connect()
            _ = await host.waitUntilOnline(timeout: Self.swarmTapTimeout)
            // The app can lock during that wait.
            guard await wait(until: { !self.tapsHeld }) else { return }
            pendingSwarmRoute = route
        case let .notice(id):
            selectedTab = .now
            show(target)
            repeat {
                guard await waitForConnection(host) else { return }
                await host.refresh()
                guard !Task.isCancelled else { return }
                // The connection dropped, or the list did not come: wait again.
                if host.status == .online, host.hasLoadedNotices, !tapsHeld { break }
                try? await Task.sleep(for: Self.tapPoll)
            } while !Task.isCancelled
            guard !Task.isCancelled else { return }
            if openNotice(hostId: host.id, noticeId: id) == .gone {
                showInboxNotice(Self.fallbackNoticeMessage)
            }
            opening = nil
        case let .session(id):
            selected = host.id
            repeat {
                if opening == nil, host.status != .online { show(target) }
                guard await waitForConnection(host) else { return }
                await loadSession(host: host, sessionID: id)
                guard !Task.isCancelled else { return }
                // The connection dropped meanwhile: wait again.
                if host.status == .online, !tapsHeld { break }
                try? await Task.sleep(for: Self.tapPoll)
            } while !Task.isCancelled
            guard !Task.isCancelled else { return }
            presentSession(host: host, sessionID: id)
        }
    }

    /// Presents the opening screen; it stays until `opening` ends.
    private func show(_ target: TapTarget) {
        opening = target
        pendingTap = target
    }

    /// Waits without a limit: the user sees the opening screen and can cancel.
    /// After a background phase it waits for the unlock again.
    private func waitForConnection(_ host: HostClient) async -> Bool {
        if host.status != .online { host.connect() }
        return await wait(until: { !self.tapsHeld && host.status == .online })
    }

    /// Returns false when a newer target or Cancel replaced this one.
    private func wait(until ready: () -> Bool) async -> Bool {
        while !Task.isCancelled {
            if ready() { return true }
            try? await Task.sleep(for: Self.tapPoll)
        }
        return false
    }

    /// The cached list can predate the session: reload before calling it missing.
    private func loadSession(host: HostClient, sessionID: String) async {
        guard Self.session(sessionID, on: host) == nil else { return }
        // Capabilities come with the notices, right after the connect.
        if !host.terminalAccess { await host.refresh() }
        if host.terminalAccess { try? await host.loadHosts() }
    }

    private func presentSession(host: HostClient, sessionID: String) {
        opening = nil
        pendingTap = nil
        guard let info = host.hostsInfo, let session = Self.session(sessionID, on: host) else {
            routeError = "This session is not open on the computer."
            return
        }
        pendingSession = PresentedSession(
            host: host,
            screen: OpenedScreen(session: session, control: info.canControl)
        )
    }

    private static func session(_ id: String, on host: HostClient) -> SessionInfo? {
        host.hostsInfo?.sessions.first { $0.id == id }
    }
}
