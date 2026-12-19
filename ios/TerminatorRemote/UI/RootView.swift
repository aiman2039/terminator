import SwiftUI

struct RootView: View {
    enum Tab: Hashable {
        case inbox
        case projects
    }

    @EnvironmentObject private var client: HostsModel
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var tab: Tab = .inbox
    @State private var linkSheet = false

    var body: some View {
        Group {
            if client.hosts.isEmpty {
                PairView()
            } else {
                TabView(selection: $tab) {
                    NoticesView()
                        .tabItem { Label("Inbox", systemImage: "tray") }
                        .tag(Tab.inbox)
                        .badge(client.answerableCount)
                    ProjectsView()
                        .tabItem { Label("Projects", systemImage: "folder") }
                        .tag(Tab.projects)
                }
            }
        }
        .animation(Theme.animation(reduceMotion), value: client.hosts.isEmpty)
        .onAppear {
            routeToInboxIfNeeded()
            if client.openedLink != nil, !client.hosts.isEmpty { linkSheet = true }
        }
        .onChange(of: client.pendingRoute) { _, _ in routeToInboxIfNeeded() }
        .onChange(of: client.inboxNotice) { _, _ in routeToInboxIfNeeded() }
        .onChange(of: client.openedLink) { _, link in
            if link != nil, !client.hosts.isEmpty { linkSheet = true }
        }
        .sheet(isPresented: $linkSheet) {
            PairView()
                .environmentObject(client)
        }
    }

    private func routeToInboxIfNeeded() {
        if client.pendingRoute != nil || client.inboxNotice != nil {
            tab = .inbox
        }
    }
}
