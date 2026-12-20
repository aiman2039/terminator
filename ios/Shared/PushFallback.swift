import Foundation
import UserNotifications

/// The alert shown when the extension cannot decrypt a push (no secrets, bad
/// payload, replayed `seq`, timeout). Built locally: the relay composes the
/// APNs title, body and userInfo, so none of its text reaches the lock screen.
enum PushFallback {
    /// Same text as the relay's generic alert (relay/src/apns.ts).
    static let title = "Terminator"
    static let body = "New notice"

    /// Keeps only the room id `r`, and only for a paired computer, so a tap can
    /// still pick the computer. No `notice`: an undecrypted push carries no
    /// notice id we can trust, so a tap opens the Inbox.
    static func content(userInfo: [AnyHashable: Any], known: [String]) -> UNNotificationContent {
        let out = UNMutableNotificationContent()
        out.title = title
        out.body = body
        if let room = PushRouting.roomId(userInfo: userInfo, known: known) {
            out.userInfo = ["r": room]
        }
        return out
    }
}
