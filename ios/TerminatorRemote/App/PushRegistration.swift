import UIKit
import UserNotifications

/// Push on/off (Settings). Off sends an empty token so the daemon stops pushing.
enum PushRegistration {
    private static let key = "pushEnabled"

    static var enabled: Bool {
        UserDefaults.standard.bool(forKey: key)
    }

    /// Current system permission, for the Settings error and Open Settings row.
    static func authorizationStatus() async -> UNAuthorizationStatus {
        await UNUserNotificationCenter.current().notificationSettings().authorizationStatus
    }

    /// Returns false when the user refused notifications. The caller shows
    /// the permission error and Open Settings action.
    @MainActor
    static func enable() async -> Bool {
        let options: UNAuthorizationOptions = [.alert, .sound, .badge]
        let granted = (try? await UNUserNotificationCenter.current().requestAuthorization(options: options)) ?? false
        UserDefaults.standard.set(granted, forKey: key)
        if granted { UIApplication.shared.registerForRemoteNotifications() }
        return granted
    }

    /// Stops notifications and waits for the empty APNs token to reach each
    /// live computer before returning, so a following disconnect does not
    /// race the clear.
    @MainActor
    static func disable() async {
        UserDefaults.standard.set(false, forKey: key)
        UIApplication.shared.unregisterForRemoteNotifications()
        HostsModel.shared.setPushToken("")
        await HostsModel.shared.flushPushTokens()
    }

    @MainActor
    static func openSystemSettings() {
        guard let url = URL(string: UIApplication.openSettingsURLString) else { return }
        UIApplication.shared.open(url)
    }
}
