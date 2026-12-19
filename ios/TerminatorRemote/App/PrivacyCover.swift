import UIKit

/// Opaque cover in its own high-level UIWindow above sheets and full-screen
/// covers. Shown as soon as the app becomes inactive (before the App
/// Switcher snapshot), kept in the background, and removed without animation
/// when active again, so terminal, chat and permission content never appears
/// in the App Switcher.
@MainActor
final class PrivacyCover {
    static let shared = PrivacyCover()
    private var window: UIWindow?

    static func shouldCover(active: Bool) -> Bool { PrivacyCoverPolicy.covers(active: active) }

    func show() {
        if window != nil { return }
        let scenes: [UIWindowScene] = UIApplication.shared.connectedScenes.compactMap {
            $0 as? UIWindowScene
        }
        var chosen: UIWindowScene?
        // UISceneActivationState: -1 unattached, 0 foreground active, 1 foreground inactive, 2 background.
        for scene in scenes {
            let state = scene.activationState.rawValue
            if state == 0 {
                chosen = scene
                break
            }
            if chosen == nil, state == 1 {
                chosen = scene
            }
        }
        guard let scene = chosen ?? scenes.first else { return }
        let cover = UIWindow(windowScene: scene)
        cover.windowLevel = UIWindow.Level.alert + 1
        cover.backgroundColor = UIColor(red: 0.043, green: 0.063, blue: 0.09, alpha: 1)
        cover.isOpaque = true
        cover.isUserInteractionEnabled = true
        let controller = UIViewController()
        controller.view.backgroundColor = UIColor(red: 0.043, green: 0.063, blue: 0.09, alpha: 1)
        controller.view.isOpaque = true
        cover.rootViewController = controller
        cover.isHidden = false
        window = cover
    }

    func hide() {
        guard let window else { return }
        window.isHidden = true
        window.rootViewController = nil
        self.window = nil
    }
}
