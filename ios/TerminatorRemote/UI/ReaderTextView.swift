import SwiftUI
import UIKit

/// Native Reader text. Edits only the changed tail of the text (and drops a
/// trimmed head), so the reading place holds while output arrives. It follows
/// the newest line only while the user has not scrolled away from it.
struct ReaderTextView: UIViewRepresentable {
    let text: String
    /// Style runs of terminal text (colors, bold, OSC 8 links).
    var runs: [ReaderRun] = []
    let markdown: Bool
    let project: String?
    let room: String?
    @Binding var style: ReaderStyle
    let controller: ReaderController
    /// An OSC 8 link: its target and visible text. A target that differs
    /// from the text asks first, like a tap in the terminal.
    var openTerminalLink: ((String, String) -> Void)?

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeUIView(context: Context) -> ReaderUITextView {
        let storage = NSTextStorage()
        let layout = NSLayoutManager()
        layout.allowsNonContiguousLayout = false
        storage.addLayoutManager(layout)
        // A phone-wide start so nothing lays out at zero width before SwiftUI
        // gives the view its size.
        let start = CGRect(x: 0, y: 0, width: 390, height: 600)
        let container = NSTextContainer(size: CGSize(width: start.width, height: CGFloat.greatestFiniteMagnitude))
        container.widthTracksTextView = true
        container.lineFragmentPadding = 0
        layout.addTextContainer(container)
        let view = ReaderUITextView(frame: start, textContainer: container)
        view.ownedStorage = storage
        view.isEditable = false
        view.isSelectable = true
        view.isFindInteractionEnabled = true
        view.alwaysBounceVertical = true
        view.isDirectionalLockEnabled = true
        view.showsHorizontalScrollIndicator = true
        view.textContainerInset = UIEdgeInsets(top: 12, left: 14, bottom: 28, right: 14)
        view.adjustsFontForContentSizeCategory = false
        view.dataDetectorTypes = []
        view.delegate = context.coordinator
        view.accessibilityIdentifier = "reader-text"
        let pinch = UIPinchGestureRecognizer(
            target: context.coordinator,
            action: #selector(Coordinator.handlePinch(_:))
        )
        view.addGestureRecognizer(pinch)
        context.coordinator.view = view
        controller.textView = view
        context.coordinator.controller = controller
        return view
    }

    func updateUIView(_ view: ReaderUITextView, context: Context) {
        let coordinator = context.coordinator
        coordinator.controller = controller
        controller.textView = view
        coordinator.markdown = markdown
        coordinator.project = project
        coordinator.room = room
        coordinator.openURL = context.environment.openURL
        coordinator.openTerminalLink = openTerminalLink
        coordinator.onStyleChange = { new in
            if style != new { style = new }
        }
        coordinator.apply(text: text, runs: markdown ? [] : runs, style: style)
    }

    @MainActor
    final class Coordinator: NSObject, UITextViewDelegate {
        weak var view: ReaderUITextView?
        weak var controller: ReaderController?
        var markdown = false
        var project: String?
        var room: String?
        var openURL: OpenURLAction?
        var openTerminalLink: ((String, String) -> Void)?
        var onStyleChange: ((ReaderStyle) -> Void)?

        private var shownText = ""
        private var shownRuns: [ReaderRun] = []
        private var shownStyle: ReaderStyle?
        private var pinchStart: Double?
        private var liveSize: Double?
        /// The top visible character, kept while the user reads older text.
        private var readingAnchor: Int?

        // MARK: Content

        func apply(text: String, runs: [ReaderRun], style: ReaderStyle) {
            guard let view else { return }
            let style = style.clamped()
            if shownStyle != style {
                let anchor = view.following ? nil : topCharacter(view)
                shownStyle = style
                liveSize = nil
                applyChrome(style, to: view)
                view.textStorage.setAttributedString(attributed(text, runs: runs, style: style))
                shownText = text
                shownRuns = runs
                updateWidth(view, style: style)
                restore(view, anchor: anchor)
                return
            }
            guard text != shownText || runs != shownRuns else { return }
            let removedHead = update(old: shownText, new: text, runs: runs, style: style, in: view)
            shownText = text
            shownRuns = runs
            updateWidth(view, style: style)
            if view.following {
                scheduleBottom(view)
            } else if removedHead > 0, !view.userScrolling, let anchor = readingAnchor {
                // Old lines left the top: move up by the same text so the
                // lines on screen stay put.
                restore(view, anchor: max(0, anchor - removedHead))
            }
            // A tail edit leaves everything above it in place: no offset
            // change, so a fling in progress keeps going.
        }

        /// Brings the shown text up to `new` with the smallest edit: drop a
        /// head that scrollback trimmed, then replace the text after the last
        /// line both share. Returns how many characters left the head.
        private func update(
            old: String,
            new: String,
            runs: [ReaderRun],
            style: ReaderStyle,
            in view: ReaderUITextView
        ) -> Int {
            let storage = view.textStorage
            if markdown {
                // Rendered text differs from the source, so diff what is shown.
                replaceTail(storage: storage, with: attributed(new, runs: [], style: style))
                return 0
            }
            var oldUnits = Array(old.utf16)
            let newUnits = Array(new.utf16)
            guard storage.length == oldUnits.count else {
                storage.setAttributedString(attributed(new, runs: runs, style: style))
                return 0
            }
            var removed = 0
            if let head = trimmedHead(old: oldUnits, new: newUnits) {
                storage.deleteCharacters(in: NSRange(location: 0, length: head))
                oldUnits.removeFirst(head)
                removed = head
            }
            var common = sharedLines(oldUnits, newUnits)
            // A style that changed on unchanged text (a moved highlight)
            // rebuilds from the start of its line too.
            if let restyled = ReaderRuns.firstChange(old: shownRuns, removedHead: removed, new: runs),
               restyled < common {
                common = restyled
                while common > 0 && newUnits[common - 1] != 0x0A { common -= 1 }
            }
            guard common > 0 else {
                storage.setAttributedString(attributed(new, runs: runs, style: style))
                return removed
            }
            let tail = String(utf16CodeUnits: Array(newUnits[common...]), count: newUnits.count - common)
            let tailRuns = ReaderRuns.slice(runs, from: common, to: newUnits.count)
            storage.beginEditing()
            storage.replaceCharacters(
                in: NSRange(location: common, length: oldUnits.count - common),
                with: attributed(tail, runs: tailRuns, style: style)
            )
            storage.endEditing()
            return removed
        }

        /// Replaces the shown text after the last line it shares with `rendered`.
        private func replaceTail(storage: NSTextStorage, with rendered: NSAttributedString) {
            let oldUnits = Array(storage.string.utf16)
            let newUnits = Array(rendered.string.utf16)
            let common = sharedLines(oldUnits, newUnits)
            guard common > 0 else {
                storage.setAttributedString(rendered)
                return
            }
            storage.beginEditing()
            storage.replaceCharacters(
                in: NSRange(location: common, length: oldUnits.count - common),
                with: rendered.attributedSubstring(from: NSRange(location: common, length: newUnits.count - common))
            )
            storage.endEditing()
        }

        /// Length of the common prefix, backed off to the start of a line so
        /// links and styles are rebuilt for whole lines only.
        private func sharedLines(_ old: [UInt16], _ new: [UInt16]) -> Int {
            var common = 0
            let limit = min(old.count, new.count)
            while common < limit && old[common] == new[common] { common += 1 }
            while common > 0 && new[common - 1] != 0x0A { common -= 1 }
            return common
        }

        /// When the scrollback dropped its oldest lines, the length of that
        /// dropped head in `old`: the start of `new` matches the text after a
        /// later line break in `old`.
        private func trimmedHead(old: [UInt16], new: [UInt16]) -> Int? {
            let probe = min(256, new.count)
            guard probe > 0, !old.isEmpty else { return nil }
            if old.count >= probe, old[0..<probe].elementsEqual(new[0..<probe]) { return nil }
            var index = 0
            var lines = 0
            while index < old.count && lines < 4096 {
                guard let newline = old[index...].firstIndex(of: 0x0A) else { return nil }
                let start = newline + 1
                lines += 1
                let length = min(probe, old.count - start)
                if length >= probe / 2, length > 0,
                   old[start..<(start + length)].elementsEqual(new[0..<length]) {
                    return start
                }
                index = start
            }
            return nil
        }

        /// Markdown renders the whole text (it is short); terminal text
        /// renders only what it is given, with its style runs.
        private func attributed(_ text: String, runs: [ReaderRun], style: ReaderStyle) -> NSAttributedString {
            let renderer = ReaderRenderer(style: style, fontSize: liveSize ?? style.fontSize, project: project, room: room)
            return markdown ? renderer.markdown(text) : renderer.terminal(text, runs: runs)
        }

        private func font(_ style: ReaderStyle) -> UIFont {
            let size = CGFloat(liveSize ?? style.fontSize)
            switch style.face {
            case .mono: return .monospacedSystemFont(ofSize: size, weight: .regular)
            case .system: return .systemFont(ofSize: size)
            }
        }

        private func applyChrome(_ style: ReaderStyle, to view: ReaderUITextView) {
            let colors = ReaderColors.of(style.palette)
            view.backgroundColor = colors.background
            view.linkTextAttributes = [
                .foregroundColor: colors.link,
                .underlineStyle: NSUnderlineStyle.single.rawValue,
            ]
            view.tintColor = colors.link
            if let dark = colors.dark {
                view.overrideUserInterfaceStyle = dark ? .dark : .light
                view.indicatorStyle = dark ? .white : .black
            } else {
                view.overrideUserInterfaceStyle = .unspecified
                view.indicatorStyle = .default
            }
            view.textContainer.widthTracksTextView = style.wrap
        }

        /// Unwrapped text: the container is as wide as the longest line.
        /// Wrapped text: the container tracks the view's width.
        private func updateWidth(_ view: ReaderUITextView, style: ReaderStyle) {
            let insets = view.textContainerInset.left + view.textContainerInset.right
            guard !style.wrap else {
                view.minContentWidth = 0
                // Tracking alone keeps the unwrapped width until the next resize.
                let width = view.bounds.width - insets
                if width > 0, view.textContainer.size.width != width {
                    view.textContainer.size = CGSize(width: width, height: CGFloat.greatestFiniteMagnitude)
                    view.setNeedsLayout()
                    let left = -view.adjustedContentInset.left
                    if view.contentOffset.x != left {
                        view.contentOffset = CGPoint(x: left, y: view.contentOffset.y)
                    }
                }
                return
            }
            let width = ceil(longestLineWidth(view.textStorage.string, style: style)) + 2
            let container = max(width, view.bounds.width - insets)
            if view.textContainer.size.width != container {
                view.textContainer.size = CGSize(width: container, height: CGFloat.greatestFiniteMagnitude)
            }
            view.minContentWidth = container + insets
        }

        /// Measures the few longest lines in the real font, so wide characters
        /// (CJK, emoji) are never clipped out of reach.
        private func longestLineWidth(_ text: String, style: ReaderStyle) -> CGFloat {
            let font = font(style)
            var longest: [Substring] = []
            for line in text.split(separator: "\n", omittingEmptySubsequences: false) {
                let count = line.utf16.count
                if longest.count < 6 {
                    longest.append(line)
                    longest.sort { $0.utf16.count > $1.utf16.count }
                } else if count > longest[longest.count - 1].utf16.count {
                    longest[longest.count - 1] = line
                    longest.sort { $0.utf16.count > $1.utf16.count }
                }
            }
            var widest: CGFloat = 0
            for line in longest {
                widest = max(widest, (String(line) as NSString).size(withAttributes: [.font: font]).width)
            }
            return widest
        }

        // MARK: Scroll position

        private func isAtBottom(_ view: UIScrollView) -> Bool {
            let inset = view.adjustedContentInset
            return view.contentOffset.y + view.bounds.height >= view.contentSize.height + inset.bottom - 40
        }

        private func clamp(_ offset: CGPoint, in view: UIScrollView) -> CGPoint {
            let inset = view.adjustedContentInset
            let maxY = max(-inset.top, view.contentSize.height + inset.bottom - view.bounds.height)
            let maxX = max(-inset.left, view.contentSize.width + inset.right - view.bounds.width)
            return CGPoint(x: min(max(offset.x, -inset.left), maxX), y: min(max(offset.y, -inset.top), maxY))
        }

        /// The first character visible at the top, to keep the reading place
        /// when the size, font or wrap changes.
        private func topCharacter(_ view: ReaderUITextView) -> Int? {
            guard view.textStorage.length > 0, view.bounds.height > 0 else { return nil }
            let point = CGPoint(
                x: 0,
                y: view.contentOffset.y + view.adjustedContentInset.top - view.textContainerInset.top
            )
            let glyph = view.layoutManager.glyphIndex(for: point, in: view.textContainer)
            return view.layoutManager.characterIndexForGlyph(at: glyph)
        }

        /// Keeps `anchor` at the top, or follows the bottom while following.
        private func restore(_ view: ReaderUITextView, anchor: Int?) {
            if view.following {
                scheduleBottom(view)
                return
            }
            guard let anchor, anchor < view.textStorage.length else { return }
            view.layoutIfNeeded()
            let glyph = view.layoutManager.glyphIndexForCharacter(at: anchor)
            let rect = view.layoutManager.lineFragmentRect(forGlyphAt: glyph, effectiveRange: nil)
            let y = rect.minY + view.textContainerInset.top - view.adjustedContentInset.top
            view.setContentOffset(clamp(CGPoint(x: view.contentOffset.x, y: y), in: view), animated: false)
        }

        private func scheduleBottom(_ view: ReaderUITextView) {
            DispatchQueue.main.async { [weak self, weak view] in
                guard let view, view.following, !view.userScrolling else { return }
                view.scrollToEnd(animated: false)
                self?.report(view)
            }
        }

        /// Published on the next turn: offsets also change inside SwiftUI
        /// view updates, which must not publish.
        private func report(_ view: UIScrollView) {
            let inset = view.adjustedContentInset
            let top = view.contentOffset.y <= -inset.top + 8
            let bottom = isAtBottom(view)
            DispatchQueue.main.async { [weak controller] in
                controller?.update(atTop: top, atBottom: bottom)
            }
        }

        func scrollViewDidScroll(_ scrollView: UIScrollView) {
            if let view = scrollView as? ReaderUITextView {
                readingAnchor = view.following ? nil : topCharacter(view)
            }
            report(scrollView)
        }

        func scrollViewWillBeginDragging(_ scrollView: UIScrollView) {
            (scrollView as? ReaderUITextView)?.following = false
        }

        func scrollViewDidEndDragging(_ scrollView: UIScrollView, willDecelerate decelerate: Bool) {
            guard !decelerate, let view = scrollView as? ReaderUITextView else { return }
            view.following = isAtBottom(view)
        }

        func scrollViewDidEndDecelerating(_ scrollView: UIScrollView) {
            guard let view = scrollView as? ReaderUITextView else { return }
            view.following = isAtBottom(view)
        }

        func scrollViewShouldScrollToTop(_ scrollView: UIScrollView) -> Bool {
            (scrollView as? ReaderUITextView)?.following = false
            return true
        }

        // MARK: Pinch

        @objc func handlePinch(_ gesture: UIPinchGestureRecognizer) {
            guard let view, let style = shownStyle else { return }
            switch gesture.state {
            case .began:
                pinchStart = style.fontSize
            case .changed:
                guard let start = pinchStart else { return }
                let size = ReaderStyle.clampSize(start * Double(gesture.scale))
                guard size != (liveSize ?? style.fontSize) else { return }
                let anchor = view.following ? nil : topCharacter(view)
                let oldSize = liveSize ?? style.fontSize
                liveSize = size
                restyle(view, from: oldSize, style: style)
                restore(view, anchor: anchor)
            case .ended:
                pinchStart = nil
                if let size = liveSize {
                    var new = style
                    new.fontSize = size
                    shownStyle = new
                    liveSize = nil
                    onStyleChange?(new)
                    Announce.say("Text size \(Int(size)) points.")
                }
            case .cancelled, .failed:
                pinchStart = nil
            default:
                break
            }
        }

        /// Applies the live pinch size to the whole text without rebuilding
        /// links or colors: every font scales by the same ratio, so headings,
        /// code and bold keep their look.
        private func restyle(_ view: ReaderUITextView, from oldSize: Double, style: ReaderStyle) {
            let storage = view.textStorage
            let base = font(style)
            let ratio = base.pointSize / CGFloat(max(oldSize, 1))
            storage.beginEditing()
            storage.enumerateAttribute(.font, in: NSRange(location: 0, length: storage.length)) { value, range, _ in
                let old = value as? UIFont ?? base
                storage.addAttribute(.font, value: old.withSize(old.pointSize * ratio), range: range)
            }
            storage.endEditing()
            updateWidth(view, style: style)
        }
    }
}
