import SwiftUI

@main
struct TerminatorRemoteApp: App {
    @UIApplicationDelegateAdaptor(AppDelegate.self) private var appDelegate
    @StateObject private var client = HostsModel.shared
    @StateObject private var links = LinkCoordinator()
    @Environment(\.scenePhase) private var scenePhase

    var body: some Scene {
        WindowGroup {
            RootView()
                .environmentObject(client)
                .environmentObject(links)
                .onOpenURL { url in
                    switch LinkRouter(preferences: links.preferences).route(url) {
                    case let .route(route):
                        client.route(route)
                    case let .file(file):
                        client.route(AppRoute(
                            room: file.room,
                            destination: .file(
                                project: file.project, path: file.path,
                                line: file.line, column: file.column
                            )
                        ))
                    case let .invalid(message):
                        client.routeError = message
                    default:
                        break
                    }
                }
                .onReceive(NotificationCenter.default.publisher(for: UserDefaults.didChangeNotification)) { _ in
                    client.policyDefaultsChanged()
                }
        }
        .onChange(of: scenePhase) { _, phase in
            switch phase {
            case .active:
                PrivacyCover.shared.hide()
                client.startPolicyObservation()
                client.connectAll()
            case .inactive:
                PrivacyCover.shared.show()
                client.lockAllUnlocks()
            case .background:
                PrivacyCover.shared.show()
                client.stopPolicyObservation()
                client.disconnectAll()
            @unknown default:
                PrivacyCover.shared.show()
            }
        }
    }
}
