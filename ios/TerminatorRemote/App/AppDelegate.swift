import UIKit
import UserNotifications

@MainActor
final class AppDelegate: NSObject, UIApplicationDelegate {
    private let notifications = NotificationDelegate()

    func application(
        _ application: UIApplication,
        didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]? = nil
    ) -> Bool {
        UNUserNotificationCenter.current().delegate = notifications
        // A tap that starts the app waits until it is active and unlocked.
        HostsModel.shared.tapsHeld = true
        // While active, the icon badge is the Needs you count of all
        // computers; a push sets it for one computer while in the background.
        // The scene's `.active` phase resets it (see TerminatorRemoteApp).
        HostsModel.shared.applyBadge = { count in
            guard UIApplication.shared.applicationState == .active else { return }
            UNUserNotificationCenter.current().setBadgeCount(count)
        }
        if PushRegistration.enabled { application.registerForRemoteNotifications() }
        return true
    }

    func applicationWillResignActive(_ application: UIApplication) {
        PrivacyCover.shared.show()
    }

    func application(_ application: UIApplication, didRegisterForRemoteNotificationsWithDeviceToken deviceToken: Data) {
        PushRegistration.recordRegistrationSuccess()
        let hex = deviceToken.map { String(format: "%02x", $0) }.joined()
        Task { @MainActor in HostsModel.shared.setPushToken(hex) }
    }

    func application(_ application: UIApplication, didFailToRegisterForRemoteNotificationsWithError error: Error) {
        PushRegistration.recordRegistrationFailure(error)
    }
}

/// Shows alerts in the foreground and refreshes the list when one arrives or is opened.
final class NotificationDelegate: NSObject, UNUserNotificationCenterDelegate {
    func userNotificationCenter(
        _ center: UNUserNotificationCenter,
        willPresent notification: UNNotification
    ) async -> UNNotificationPresentationOptions {
        await HostsModel.shared.refreshAll()
        return [.banner, .sound]
    }

    func userNotificationCenter(_ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse) async {
        // Route by host and notice id only. The alert title and body are never
        // read here, so opt-in notice text never leaks into routing or actions.
        let userInfo = response.notification.request.content.userInfo
        await HostsModel.shared.handleNotificationTap(userInfo: userInfo)
    }
}
