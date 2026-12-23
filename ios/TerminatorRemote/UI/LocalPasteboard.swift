import UIKit

/// The one place the app writes the clipboard: the text stays on this iPhone
/// (never Universal Clipboard) and expires, since it can be code, a command
/// or terminal output.
enum LocalPasteboard {
    static let lifetime: TimeInterval = 10 * 60

    static func options(now: Date = Date()) -> [UIPasteboard.OptionsKey: Any] {
        [.localOnly: true, .expirationDate: now.addingTimeInterval(lifetime)]
    }

    static var string: String? {
        get { UIPasteboard.general.string }
        set {
            guard let newValue else { return }
            UIPasteboard.general.setItems([[UIPasteboard.typeAutomatic: newValue]], options: options())
        }
    }
}
