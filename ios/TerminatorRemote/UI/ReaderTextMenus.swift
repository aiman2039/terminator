import SwiftUI
import UIKit

/// Edit menus and link taps of the Reader text: only actions that stay on
/// this iPhone, and every link through the app's own link rules.
extension ReaderTextView.Coordinator {
    // MARK: Menus

    /// The edit menu keeps only actions that stay on this iPhone.
    func textView(
        _ textView: UITextView,
        editMenuForTextIn range: NSRange,
        suggestedActions: [UIMenuElement]
    ) -> UIMenu? {
        UIMenu(children: Self.localOnly(suggestedActions))
    }

    private static let offDeviceMenus: Set<UIMenu.Identifier> = [.share, .lookup, .learn]

    static func localOnly(_ elements: [UIMenuElement]) -> [UIMenuElement] {
        elements.compactMap { (element: UIMenuElement) -> UIMenuElement? in
            if let menu = element as? UIMenu {
                guard !offDeviceMenus.contains(menu.identifier) else { return nil }
                let children = localOnly(menu.children)
                return children.isEmpty ? nil : menu.replacingChildren(children)
            }
            if let command = element as? UICommand,
               ReaderUITextView.offDeviceActions.contains(NSStringFromSelector(command.action)) {
                return nil
            }
            return element
        }
    }

    // MARK: Links

    func textView(
        _ textView: UITextView,
        primaryActionFor textItem: UITextItem,
        defaultAction: UIAction
    ) -> UIAction? {
        guard case let .link(url) = textItem.content else { return defaultAction }
        let terminal = terminalLink(in: textView, at: textItem.range)
        return UIAction { [weak self] _ in self?.open(url, terminal: terminal) }
    }

    /// Link menus never offer the system Open in Safari: every link goes
    /// through the app's link rules.
    func textView(
        _ textView: UITextView,
        menuConfigurationFor textItem: UITextItem,
        defaultMenu: UIMenu
    ) -> UITextItem.MenuConfiguration? {
        guard case let .link(url) = textItem.content else {
            return UITextItem.MenuConfiguration(menu: defaultMenu)
        }
        let terminal = terminalLink(in: textView, at: textItem.range)
        let open = UIAction(title: "Open", image: UIImage(systemName: "arrow.up.right.square")) { [weak self] _ in
            self?.open(url, terminal: terminal)
        }
        let copy = UIAction(title: "Copy Link", image: UIImage(systemName: "doc.on.doc")) { _ in
            UIPasteboard.general.setItems(
                [[UIPasteboard.typeAutomatic: url.absoluteString]],
                options: [UIPasteboard.OptionsKey.localOnly: true]
            )
        }
        return UITextItem.MenuConfiguration(menu: UIMenu(children: [open, copy]))
    }

    /// The OSC 8 target and visible text of a link range, if it is one.
    private func terminalLink(in textView: UITextView, at range: NSRange) -> (target: String, shown: String)? {
        let storage = textView.textStorage
        guard range.location < storage.length,
              let target = storage.attribute(.readerTerminalLink, at: range.location, effectiveRange: nil) as? String
        else { return nil }
        var full = NSRange(location: 0, length: 0)
        _ = storage.attribute(
            .readerTerminalLink,
            at: range.location,
            longestEffectiveRange: &full,
            in: NSRange(location: 0, length: storage.length)
        )
        return (target, (storage.string as NSString).substring(with: full))
    }

    /// OSC 8 links go through the terminal link rules (a hidden target
    /// asks first); every other link through the app's openURL.
    private func open(_ url: URL, terminal: (target: String, shown: String)?) {
        if let terminal, let openTerminalLink {
            openTerminalLink(terminal.target, terminal.shown)
        } else {
            openURL?(url)
        }
    }
}
