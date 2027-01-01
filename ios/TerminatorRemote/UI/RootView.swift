import SwiftUI
import UIKit

struct RootView: View {
    enum Tab: Hashable {
        case now
        case projects
    }

    @EnvironmentObject private var client: HostsModel
    @EnvironmentObject private var links: LinkCoordinator
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.scenePhase) private var scenePhase
    @StateObject private var now = NowModel.shared
    @AppStorage(ProgressActivityController.enabledKey) private var progressActivity = false
    @State private var tab: Tab = .now
    @State private var linkSheet = false
    /// The swarm push route on screen; `client.pendingSwarmRoute` is cleared
    /// once it moves here.
    @State private var swarmSheet: SwarmRoute?
    /// The notice or the waiting target on screen (`client.pendingTap`).
    @State private var tapSheet: TapTarget?
    /// The newest reset; an older one that ends later changes nothing.
    @State private var resets = 0

    var body: some View {
        Group {
            if client.hosts.isEmpty || client.namingFirst {
                PairView()
                    .environmentObject(links)
            } else {
                TabView(selection: tabBinding) {
                    NowView()
                        .environmentObject(now)
                        .tabItem { Label("Now", systemImage: "dot.radiowaves.left.and.right") }
                        .tag(Tab.now)
                        .badge(now.counts.needsYou)
                    ProjectsView()
                        .tabItem { Label("Projects", systemImage: "folder") }
                        .tag(Tab.projects)
                }
            }
        }
        .animation(Theme.animation(reduceMotion), value: client.hosts.isEmpty)
        .onAppear {
            now.attach(client)
            links.onRoute = { [weak client] route in client?.route(route) }
            routeToNowIfNeeded()
            if client.openedLink != nil, !client.hosts.isEmpty { linkSheet = true }
            presentSwarmRoute(client.pendingSwarmRoute)
            presentTap(client.pendingTap)
            presentSession(client.pendingSession)
        }
        // Sessions and swarm boards are polled only while the app is active.
        .task(id: scenePhase == .active) {
            if scenePhase == .active { await now.poll() }
        }
        .onChange(of: now.counts) { _, _ in syncProgressActivity() }
        .onChange(of: now.refreshRevision) { _, _ in syncProgressActivity() }
        .onChange(of: progressActivity) { _, _ in syncProgressActivity() }
        .onChange(of: client.pendingTap) { _, target in presentTap(target) }
        .onChange(of: client.pendingSession?.id) { _, _ in presentSession(client.pendingSession) }
        .onChange(of: client.pendingSwarmRoute) { _, route in presentSwarmRoute(route) }
        .onChange(of: client.inboxNotice) { _, message in
            routeToNowIfNeeded()
            // The message shows on Now, behind any open sheet or cover.
            if message != nil { Task { await closeAll() } }
        }
        .onChange(of: client.routeError) { _, message in
            // One presentation at a time: close the others, then show it.
            guard let message, tapSheet != nil || client.presentedSession != nil else { return }
            Task {
                if await closeAll() { client.routeError = message }
            }
        }
        .onChange(of: client.selectedTab) { _, selected in
            let wanted: Tab = selected == .projects ? .projects : .now
            if tab != wanted { tab = wanted }
        }
        .onChange(of: client.openedLink) { _, link in
            if link != nil, !client.hosts.isEmpty { linkSheet = true }
        }
        .sheet(isPresented: $linkSheet, onDismiss: { client.openedLink = nil }) {
            PairView()
                .environmentObject(client)
                .environmentObject(links)
        }
        .sheet(item: $links.prompt) { prompt in
            LinkPromptView(prompt: prompt).environmentObject(links)
        }
        // A swarm push tap opens its board or task by id.
        .sheet(item: $swarmSheet) { route in
            if let host = client.host(route.hostId) {
                SwarmRouteScreen(host: host, route: route)
                    .environmentObject(client)
                    .environmentObject(links)
            }
        }
        // A notification tap, on top: the wait for its computer, then its notice.
        .sheet(item: $tapSheet) { target in
            TapScreen(target: target)
                .environmentObject(client)
                .environmentObject(links)
        }
        .overlay(alignment: .top) {
            if let toast = links.toast {
                Text(toast)
                    .font(.footnote.weight(.medium))
                    .padding(.horizontal, 14)
                    .padding(.vertical, 8)
                    .background(.regularMaterial, in: Capsule())
                    .shadow(color: .black.opacity(0.15), radius: 8, y: 3)
                    .padding(.top, 6)
                    .transition(.move(edge: .top).combined(with: .opacity))
            }
        }
        .animation(.default, value: links.toast)
        .fullScreenCover(
            item: Binding(
                get: { client.presentedSession },
                set: { if $0 == nil { client.presentedSession = nil } }
            )
        ) { item in
            SessionScreen(host: item.host, opened: item.screen)
                .id(item.screen.id)
                .environmentObject(client)
                .environmentObject(links)
        }
        .fullScreenCover(
            isPresented: Binding(
                get: { client.routeError != nil },
                set: { if !$0 { client.routeError = nil } }
            )
        ) {
            RouteErrorView(message: client.routeError ?? "")
        }
    }

    private var tabBinding: Binding<Tab> {
        Binding(
            get: { tab },
            set: { new in
                tab = new
                client.selectedTab = new == .projects ? .projects : .now
            }
        )
    }

    /// Closes whatever is presented (session, link, error, notice, Now sheets
    /// or deeper screens). Returns false when a newer reset replaced this one.
    @discardableResult
    private func closeAll() async -> Bool {
        resets += 1
        let mine = resets
        // UIKit dismisses nested presentations too; the state below is
        // cleared after so nothing presents again on the next update.
        await PresentationReset.dismissAll()
        guard mine == resets else { return false }
        linkSheet = false
        links.prompt = nil
        swarmSheet = nil
        tapSheet = nil
        client.presentedSession = nil
        client.routeError = nil
        // Let SwiftUI take the cleared state before something new presents.
        try? await Task.sleep(for: .milliseconds(50))
        return mine == resets
    }

    /// A swarm push tap closes everything, then opens its board or task.
    private func presentSwarmRoute(_ route: SwarmRoute?) {
        guard let route else { return }
        Task { @MainActor in
            // A newer tap can replace this one while dismissing.
            guard await closeAll(), client.pendingSwarmRoute == route else { return }
            client.pendingSwarmRoute = nil
            swarmSheet = route
        }
    }

    private func presentTap(_ target: TapTarget?) {
        guard let target else { return }
        Task { @MainActor in
            guard await closeAll(), client.pendingTap == target else { return }
            client.pendingTap = nil
            tapSheet = target
        }
    }

    private func presentSession(_ session: PresentedSession?) {
        guard let session else { return }
        Task { @MainActor in
            guard await closeAll(), client.pendingSession?.id == session.id else { return }
            client.pendingSession = nil
            client.presentedSession = session
        }
    }

    private func routeToNowIfNeeded() {
        if client.inboxNotice != nil {
            tab = .now
            client.selectedTab = .now
        }
    }

    /// Live Activity counts follow Now while the app is active; the
    /// background disconnect must not end or zero them.
    private func syncProgressActivity() {
        guard scenePhase == .active else { return }
        ProgressActivityController.shared.sync(now.counts, enabled: progressActivity)
    }
}

/// A deep link that points at a computer, session, notice or project that
/// is not here. Nothing is sent or answered.
private struct RouteErrorView: View {
    let message: String

    @Environment(\.dismiss) private var dismiss

    init(message: String) {
        self.message = message
    }

    var body: some View {
        VStack(spacing: 16) {
            Image(systemName: "link.badge.plus")
                .font(.system(size: 52))
                .foregroundStyle(.orange)
            Text("Link Not Available")
                .font(.title2.bold())
            Text(message)
                .multilineTextAlignment(.center)
                .foregroundStyle(.secondary)
            Button("Close") { dismiss() }
                .buttonStyle(.borderedProminent)
        }
        .padding(32)
    }
}

/// Dismisses every sheet and full-screen cover of the app window, including
/// ones owned by nested views, and returns when the dismissal finished.
@MainActor
enum PresentationReset {
    static func dismissAll() async {
        let windows = UIApplication.shared.connectedScenes
            .compactMap { $0 as? UIWindowScene }
            .flatMap(\.windows)
            .filter { $0.windowLevel == .normal }
        let root = (windows.first(where: \.isKeyWindow) ?? windows.first)?.rootViewController
        guard let root, root.presentedViewController != nil else { return }
        let state = DismissState()
        await withCheckedContinuation { (done: CheckedContinuation<Void, Never>) in
            let finish: @MainActor () -> Void = {
                guard !state.finished else { return }
                state.finished = true
                done.resume()
            }
            root.dismiss(animated: true) { finish() }
            // A dismissal that overlaps another may never call back.
            Task { @MainActor in
                try? await Task.sleep(for: .seconds(1.5))
                finish()
            }
        }
    }
}

@MainActor
private final class DismissState {
    var finished = false
}
