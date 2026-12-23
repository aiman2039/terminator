import UIKit

/// Opaque cover in its own high-level UIWindow above sheets and full-screen
/// covers. Shown as soon as the app becomes inactive (before the App
/// Switcher snapshot), kept in the background, and removed without animation
/// when active again, so terminal, chat and permission content never appears
/// in the App Switcher. After a background phase it stays as the lock screen
/// until a new Face ID approval (`AppLock`).
@MainActor
final class PrivacyCover {
    static let shared = PrivacyCover()
    private var window: UIWindow?
    private var controller: CoverController?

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
        cover.backgroundColor = CoverController.background
        cover.isOpaque = true
        cover.isUserInteractionEnabled = true
        let controller = CoverController()
        cover.rootViewController = controller
        cover.isHidden = false
        window = cover
        self.controller = controller
    }

    /// The cover with an Unlock button. The keyboard of the hidden screen
    /// closes, so it neither covers the button nor takes keys.
    func showLocked(prompting: Bool, unlock: @escaping () -> Void) {
        show()
        window?.windowScene?.windows
            .filter { $0 !== window }
            .forEach { _ = $0.endEditing(true) }
        controller?.showLock(prompting: prompting, unlock: unlock)
    }

    func hide() {
        guard let window else { return }
        window.isHidden = true
        window.rootViewController = nil
        self.window = nil
        controller = nil
    }
}

/// The plain cover, plus the lock message and button once locked.
private final class CoverController: UIViewController {
    static let background = UIColor(red: 0.043, green: 0.063, blue: 0.09, alpha: 1)

    private var button: UIButton?
    private var unlock: (() -> Void)?

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = Self.background
        view.isOpaque = true
    }

    func showLock(prompting: Bool, unlock: @escaping () -> Void) {
        self.unlock = unlock
        if button == nil { buildLock() }
        button?.isEnabled = !prompting
    }

    private func buildLock() {
        view.accessibilityViewIsModal = true
        let icon = UIImageView(image: UIImage(
            systemName: "lock.fill",
            withConfiguration: UIImage.SymbolConfiguration(textStyle: .largeTitle)
        ))
        icon.tintColor = .white
        icon.isAccessibilityElement = false

        let title = UILabel()
        title.text = "Terminator Remote is locked"
        title.font = .preferredFont(forTextStyle: .headline)
        title.adjustsFontForContentSizeCategory = true
        title.textColor = .white
        title.textAlignment = .center
        title.numberOfLines = 0

        var configuration = UIButton.Configuration.filled()
        configuration.title = "Unlock with Face ID"
        configuration.image = UIImage(systemName: "faceid")
        configuration.imagePadding = 8
        configuration.buttonSize = .large
        let button = UIButton(
            configuration: configuration,
            primaryAction: UIAction { [weak self] _ in self?.unlock?() }
        )
        self.button = button

        let stack = UIStackView(arrangedSubviews: [icon, title, button])
        stack.axis = .vertical
        stack.alignment = .center
        stack.spacing = 20
        stack.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(stack)
        NSLayoutConstraint.activate([
            stack.centerXAnchor.constraint(equalTo: view.centerXAnchor),
            stack.centerYAnchor.constraint(equalTo: view.centerYAnchor),
            stack.leadingAnchor.constraint(greaterThanOrEqualTo: view.layoutMarginsGuide.leadingAnchor),
            stack.trailingAnchor.constraint(lessThanOrEqualTo: view.layoutMarginsGuide.trailingAnchor),
        ])
        UIAccessibility.post(notification: .screenChanged, argument: title)
    }
}
