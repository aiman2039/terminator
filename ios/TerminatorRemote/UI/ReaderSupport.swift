import SwiftUI
import UIKit

/// Scroll position and commands for one Reader.
@MainActor
final class ReaderController: ObservableObject {
    @Published var atBottom = true
    @Published var atTop = true
    weak var textView: ReaderUITextView?

    func scrollToBottom(animated: Bool = true) {
        textView?.following = true
        textView?.scrollToEnd(animated: animated)
    }

    func scrollToTop(animated: Bool = true) {
        textView?.following = false
        textView?.scrollToStart(animated: animated)
    }

    /// All Reader text, as shown.
    func allText() -> String { textView?.text ?? "" }

    /// Opens the system Find bar over the Reader text.
    func find() {
        textView?.following = false
        textView?.findInteraction?.presentFindNavigator(showingReplace: false)
    }

    func update(atTop top: Bool, atBottom bottom: Bool) {
        if atTop != top { atTop = top }
        if atBottom != bottom { atBottom = bottom }
    }
}

/// Colors of one Reader palette.
struct ReaderColors {
    let background: UIColor
    let text: UIColor
    let link: UIColor
    let dark: Bool?

    static func of(_ palette: ReaderStyle.Palette) -> ReaderColors {
        switch palette {
        case .system:
            return ReaderColors(background: .systemBackground, text: .label, link: .link, dark: nil)
        case .light:
            return ReaderColors(background: rgb(255, 255, 255), text: rgb(28, 28, 30), link: rgb(0, 100, 210), dark: false)
        case .sepia:
            return ReaderColors(background: rgb(246, 240, 226), text: rgb(66, 50, 32), link: rgb(150, 80, 10), dark: false)
        case .dark:
            return ReaderColors(background: rgb(28, 28, 30), text: rgb(232, 232, 237), link: rgb(110, 175, 255), dark: true)
        case .terminal:
            return ReaderColors(background: rgb(11, 16, 23), text: rgb(219, 232, 245), link: rgb(126, 200, 255), dark: true)
        }
    }

    var swiftUIBackground: Color { Color(uiColor: background) }

    /// The color scheme for chrome around this palette; nil follows the system.
    var scheme: ColorScheme? {
        dark.map { $0 ? .dark : .light }
    }

    private static func rgb(_ r: CGFloat, _ g: CGFloat, _ b: CGFloat) -> UIColor {
        UIColor(red: r / 255, green: g / 255, blue: b / 255, alpha: 1)
    }
}

/// A TextKit 1 text view: fast for long scrollback, selectable, searchable,
/// and able to scroll sideways when lines are not wrapped.
final class ReaderUITextView: UITextView {
    /// TextKit 1 storage. The view only holds its container, and the
    /// container's links back are weak, so the storage is kept here.
    var ownedStorage: NSTextStorage?

    /// The reader follows new output only while this is on. Dragging turns
    /// it off; ending a scroll at the bottom or Newest turns it back on.
    var following = true

    /// Content stays at least this wide, so unwrapped lines scroll sideways.
    var minContentWidth: CGFloat = 0 {
        didSet { if oldValue != minContentWidth { contentSize = super.contentSize } }
    }

    override var contentSize: CGSize {
        get { super.contentSize }
        set { super.contentSize = CGSize(width: max(newValue.width, minContentWidth), height: newValue.height) }
    }

    /// True while the user's finger or a fling moves the view.
    var userScrolling: Bool { isTracking || isDragging || isDecelerating }

    private var followedSize = CGSize.zero
    private var followedHeight: CGFloat = 0

    /// While following, the newest line stays in view through every layout:
    /// the first sizing by SwiftUI, a rotation, re-wrapping and text growth.
    /// A Reader therefore opens at the bottom, and keeps the user's place
    /// once they scroll up (dragging turns following off).
    override func layoutSubviews() {
        super.layoutSubviews()
        guard following, !userScrolling, bounds.height > 0, textStorage.length > 0 else { return }
        let size = bounds.size
        let height = contentSize.height
        guard size != followedSize || height != followedHeight else { return }
        followedSize = size
        followedHeight = height
        let inset = adjustedContentInset
        let y = max(-inset.top, height + inset.bottom - size.height)
        if contentOffset.y != y { contentOffset = CGPoint(x: contentOffset.x, y: y) }
    }

    /// Copies stay on this iPhone, like every other terminal text copy.
    override func copy(_ sender: Any?) {
        guard let range = selectedTextRange, let text = text(in: range), !text.isEmpty else { return }
        UIPasteboard.general.setItems(
            [[UIPasteboard.typeAutomatic: text]],
            options: [UIPasteboard.OptionsKey.localOnly: true]
        )
    }

    /// Actions that hand the selection to another app or a web service.
    static let offDeviceActions: Set<String> = [
        "_share:", "_translate:", "_define:", "_lookup:", "_searchWeb:", "_addShortcut:",
    ]

    /// Copy, Select All and Find stay; Share, Translate and Look Up go.
    override func canPerformAction(_ action: Selector, withSender sender: Any?) -> Bool {
        if Self.offDeviceActions.contains(NSStringFromSelector(action)) { return false }
        return super.canPerformAction(action, withSender: sender)
    }

    /// Bottom of the text; the sideways position stays where the user put it.
    func scrollToEnd(animated: Bool) {
        layoutIfNeeded()
        let inset = adjustedContentInset
        let y = max(-inset.top, contentSize.height + inset.bottom - bounds.height)
        let maxX = max(-inset.left, contentSize.width + inset.right - bounds.width)
        let x = min(max(contentOffset.x, -inset.left), maxX)
        setContentOffset(CGPoint(x: x, y: y), animated: animated)
    }

    func scrollToStart(animated: Bool) {
        let inset = adjustedContentInset
        setContentOffset(CGPoint(x: -inset.left, y: -inset.top), animated: animated)
    }
}

extension ReaderColors {
    /// Text and background as RGB in light or dark mode, for terminal
    /// color mapping (fixed palettes give the same answer for both).
    func rgb(dark: Bool) -> (text: RGB, background: RGB) {
        let traits = UITraitCollection(userInterfaceStyle: dark ? .dark : .light)
        return (Self.rgb(of: text, traits), Self.rgb(of: background, traits))
    }

    private static func rgb(of color: UIColor, _ traits: UITraitCollection) -> RGB {
        var r: CGFloat = 0
        var g: CGFloat = 0
        var b: CGFloat = 0
        var a: CGFloat = 0
        color.resolvedColor(with: traits).getRed(&r, green: &g, blue: &b, alpha: &a)
        return RGB(Double(min(max(r, 0), 1)), Double(min(max(g, 0), 1)), Double(min(max(b, 0), 1)))
    }
}
