import SwiftUI

@main
struct TerminatorRemoteApp: App {
    @UIApplicationDelegateAdaptor(AppDelegate.self) private var appDelegate
    @StateObject private var client = RemoteClient.shared
    @Environment(\.scenePhase) private var scenePhase

    var body: some Scene {
        WindowGroup {
            RootView()
                .environmentObject(client)
                .onOpenURL { url in
                    if let link = try? PairingLink(parsing: url.absoluteString) {
                        client.openedLink = link
                    }
                }
        }
        .onChange(of: scenePhase) { _, phase in
            switch phase {
            case .active: client.connect()
            case .background: client.disconnect()
            default: break
            }
        }
    }
}
