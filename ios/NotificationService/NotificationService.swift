import Foundation
import UserNotifications

/// Replaces the generic "New notice" alert with the decrypted one.
/// Any failure (no secrets, bad payload, replayed `seq`) or timeout shows a
/// generic alert built locally (`PushFallback`), never the relay's own text.
final class NotificationService: UNNotificationServiceExtension {
    private var contentHandler: ((UNNotificationContent) -> Void)?
    private var generic: UNNotificationContent?

    override func didReceive(
        _ request: UNNotificationRequest,
        withContentHandler contentHandler: @escaping (UNNotificationContent) -> Void
    ) {
        self.contentHandler = contentHandler
        let store = PushSecretsStore()
        let fallback = PushFallback.content(userInfo: request.content.userInfo, known: store.rooms())
        generic = fallback
        contentHandler(Self.decrypted(request.content, store: store) ?? fallback)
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
        guard saved != nil, let opened else { return nil }
        // Fresh content, not a copy: the relay composes the APNs subtitle and
        // userInfo, so only decrypted fields and the checked room id are kept.
        let out = UNMutableNotificationContent()
        out.title = opened.alert.title
        // The user's own name for the computer, saved only on this iPhone.
        if let name = store.name(roomId: room) { out.subtitle = name }
        out.body = PushPresentation.genericBody(kind: opened.alert.kind)
        // No notice text without the notice-text opt-in and managed policy allow.
        // Managed policy is also enforced here in the extension process.
        if ManagedPolicyStore.noticeTextAllowed(store: policyStore),
           let body = opened.alert.body {
            out.body = body
        }
        // Routing ids only (never the title or body), the thread and the badge.
        out.userInfo = PushPresentation.userInfo(opened.alert, room: room)
        out.threadIdentifier = PushPresentation.threadIdentifier(opened.alert, room: room)
        if let badge = PushPresentation.badge(opened.alert) { out.badge = badge }
        return out
    }
}
