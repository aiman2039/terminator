import SwiftUI

struct RootView: View {
    @EnvironmentObject private var client: HostsModel

    var body: some View {
        Group {
            if client.hosts.isEmpty {
                PairView()
            } else {
                TabView {
                    NoticesView()
                        .tabItem { Label("Inbox", systemImage: "tray") }
                    ProjectsView()
                        .tabItem { Label("Projects", systemImage: "folder") }
                }
            }
        }
        .animation(.default, value: client.hosts.isEmpty)
    }
}
