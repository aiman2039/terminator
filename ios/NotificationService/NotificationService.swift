import Foundation
import UserNotifications

/// Replaces the generic "New notice" alert with the decrypted one.
/// Any failure (no secrets, bad payload, replayed `seq`) keeps the generic text.
final class NotificationService: UNNotificationServiceExtension {
    private var contentHandler: ((UNNotificationContent) -> Void)?
    private var generic: UNNotificationContent?

    override func didReceive(
        _ request: UNNotificationRequest,
        withContentHandler contentHandler: @escaping (UNNotificationContent) -> Void
    ) {
        self.contentHandler = contentHandler
        generic = request.content
        contentHandler(Self.decrypted(request.content) ?? request.content)
        self.contentHandler = nil
    }

    override func serviceExtensionTimeWillExpire() {
        if let contentHandler, let generic { contentHandler(generic) }
        contentHandler = nil
    }

    /// The APNs body `r` (room id) picks the computer's push key and `seq` record.
    static func decrypted(
        _ content: UNNotificationContent,
        store: PushSecretsStore = PushSecretsStore(),
        policyStore: ManagedPolicyStore = ManagedPolicyStore()
    ) -> UNNotificationContent? {
        guard let encoded = content.userInfo["c"] as? String,
              let payload = Base64URL.decode(encoded),
              let room = PushRouting.roomId(userInfo: content.userInfo, known: store.rooms())
        else { return nil }
        var opened: (seq: UInt64, alert: PushAlert)?
        let saved: PushSecrets?
        do {
            saved = try store.update(roomId: room, { secrets in
                guard let result = try? PushCrypto.open(
                    payload: payload,
                    pushKey: secrets.pushKey,
                    roomId: secrets.roomId,
                    deviceId: secrets.deviceId
                ), secrets.replay.accept(result.seq) else { return false }
                opened = result
                return true
            })
        } catch {
            return nil
        }
        guard saved != nil, let opened,
              let out = content.mutableCopy() as? UNMutableNotificationContent
        else { return nil }
        out.title = opened.alert.title
        // No body without the notice-text opt-in and managed policy allow.
        // Managed policy is also enforced here in the extension process.
        if ManagedPolicyStore.noticeTextAllowed(store: policyStore),
           let body = opened.alert.body {
            out.body = body
        }
        if let notice = opened.alert.notice { out.userInfo["notice"] = notice }
        out.userInfo["r"] = room
        return out
    }
}
