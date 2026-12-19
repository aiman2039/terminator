import SwiftUI

struct RootView: View {
    enum Tab: Hashable {
        case inbox
        case projects
        case swarms
    }

    @EnvironmentObject private var client: HostsModel
    @EnvironmentObject private var links: LinkCoordinator
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var tab: Tab = .inbox
    @State private var linkSheet = false

    var body: some View {
        Group {
            if client.hosts.isEmpty {
                PairView()
                    .environmentObject(links)
            } else {
                TabView(selection: tabBinding) {
                    NoticesView()
                        .tabItem { Label("Inbox", systemImage: "tray") }
                        .tag(Tab.inbox)
                        .badge(client.answerableCount)
                    ProjectsView()
                        .tabItem { Label("Projects", systemImage: "folder") }
                        .tag(Tab.projects)
                    SwarmsView()
                        .tabItem { Label("Swarms", systemImage: "square.stack.3d.up") }
                        .tag(Tab.swarms)
                }
            }
        }
        .animation(Theme.animation(reduceMotion), value: client.hosts.isEmpty)
        .onAppear {
            links.onRoute = { [weak client] route in client?.route(route) }
            routeToInboxIfNeeded()
            if client.openedLink != nil, !client.hosts.isEmpty { linkSheet = true }
        }
        .onChange(of: client.pendingRoute) { _, _ in routeToInboxIfNeeded() }
        .onChange(of: client.inboxNotice) { _, _ in routeToInboxIfNeeded() }
        .onChange(of: client.resolvingNotificationTap) { _, _ in routeToInboxIfNeeded() }
        .onChange(of: client.selectedTab) { _, selected in
            let wanted: Tab = selected == .projects ? .projects : .inbox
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
                if new != .swarms {
                    client.selectedTab = new == .projects ? .projects : .inbox
                }
            }
        )
    }

    private func routeToInboxIfNeeded() {
        if client.pendingRoute != nil || client.inboxNotice != nil || client.resolvingNotificationTap {
            tab = .inbox
            client.selectedTab = .inbox
        }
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
