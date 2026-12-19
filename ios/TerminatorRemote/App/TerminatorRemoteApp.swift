import SwiftUI

@main
struct TerminatorRemoteApp: App {
    @UIApplicationDelegateAdaptor(AppDelegate.self) private var appDelegate
    @StateObject private var client = HostsModel.shared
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
                .onReceive(NotificationCenter.default.publisher(for: UserDefaults.didChangeNotification)) { _ in
                    client.policyDefaultsChanged()
                }
        }
        .onChange(of: scenePhase) { _, phase in
            switch phase {
            case .active:
                client.startPolicyObservation()
                client.connectAll()
            case .background:
                client.stopPolicyObservation()
                client.disconnectAll()
            default: break
            }
        }
    }
}
