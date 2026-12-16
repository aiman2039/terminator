import UIKit
import UserNotifications

/// Push on/off (Settings). Off sends an empty token so the daemon stops pushing.
enum PushRegistration {
    private static let key = "pushEnabled"

    static var enabled: Bool {
        UserDefaults.standard.bool(forKey: key)
    }

    /// Returns false when the user refused notifications.
    @MainActor
    static func enable() async -> Bool {
        let options: UNAuthorizationOptions = [.alert, .sound, .badge]
        let granted = (try? await UNUserNotificationCenter.current().requestAuthorization(options: options)) ?? false
        UserDefaults.standard.set(granted, forKey: key)
        if granted { UIApplication.shared.registerForRemoteNotifications() }
        return granted
    }

    @MainActor
    static func disable() {
        UserDefaults.standard.set(false, forKey: key)
        UIApplication.shared.unregisterForRemoteNotifications()
        RemoteClient.shared.setPushToken("")
    }
}
