import SwiftTerm
import SwiftUI
import UIKit

/// Viewport actions the terminal screen menu can trigger.
final class TerminalViewport: ObservableObject {
    fileprivate var fitWidthAction: (() -> Void)?
    fileprivate var readableAction: (() -> Void)?
    fileprivate var selectedTextAction: (() -> String?)?
    fileprivate var readTextAction: (() -> ReaderContent)?
    fileprivate var dismissKeyboardAction: (() -> Void)?
    fileprivate var toggleKeyboardAction: (() -> Void)?
    fileprivate var scrollUpAction: (() -> Void)?
    fileprivate var scrollDownAction: (() -> Void)?
    /// The coordinator whose actions are installed right now.
    fileprivate weak var owner: AnyObject?

    func fitWidth() { fitWidthAction?() }
    func readable() { readableAction?() }
    func selectedText() -> String? { selectedTextAction?() }
    /// Full terminal text, including scrollback, with its cell styles.
    func readText() -> ReaderContent { readTextAction?() ?? .empty }
    func dismissKeyboard() { dismissKeyboardAction?() }
    func toggleKeyboard() { toggleKeyboardAction?() }
    /// Scrolls terminal history by one page without sending any key.
    func scrollUp() { scrollUpAction?() }
    func scrollDown() { scrollDownAction?() }

    /// Drops the actions only while they belong to `owner`: a terminal view
    /// SwiftUI tears down after it built the next one must not unhook it.
    fileprivate func detach(_ owner: AnyObject) {
        guard self.owner === owner else { return }
        self.owner = nil
        fitWidthAction = nil
        readableAction = nil
        selectedTextAction = nil
        readTextAction = nil
        dismissKeyboardAction = nil
        toggleKeyboardAction = nil
        scrollUpAction = nil
        scrollDownAction = nil
    }
}

/// Root container that reports size changes (keyboard, rotation) back to the
/// coordinator even when SwiftUI does not call `updateUIView`.
final class TerminalContainerView: UIView {
    var onLayout: ((CGSize) -> Void)?

    override func layoutSubviews() {
        super.layoutSubviews()
        onLayout?(bounds.size)
    }
}

/// SwiftTerm's `TerminalView` in a panning/zooming scroll view (view mode,
/// desktop grid). With reflow the terminal itself is the scrolling view: the
/// phone grid fits the screen and SwiftTerm's own scroll view shows its
/// scrollback. Pinch changes the saved text size and resizes the PTY.
struct TerminalHost: UIViewRepresentable {
    @ObservedObject var model: TerminalModel
    @ObservedObject var bar: KeyBarState
    @ObservedObject var viewport: TerminalViewport
    /// The cols × rows that fit the phone screen at the current font.
    @Binding var phoneSize: (rows: Int, cols: Int)?
    let textScale: Double
    let readerActive: Bool
    let onScaleChange: (Double) -> Void
    /// The text size a pinch would pick, while it runs; nil when it ends.
    let onPinchPreview: (Double?) -> Void
    let onReaderText: (ReaderContent) -> Void
    /// A tapped link: the target, and the visible text of an OSC 8 link
    /// (nil for a link found in the visible text itself).
    let openLink: (String, String?) -> Void
    /// Pasted text: the screen applies the paste rules.
    let askPaste: (String) -> Void

    static let background = UIColor(red: 0.043, green: 0.063, blue: 0.09, alpha: 1)

    func makeCoordinator() -> Coordinator {
        Coordinator(
            model: model,
            bar: bar,
            viewport: viewport,
            phoneSize: $phoneSize,
            textScale: textScale,
            readerActive: readerActive,
            onScaleChange: onScaleChange,
            onPinchPreview: onPinchPreview,
            onReaderText: onReaderText,
            openLink: openLink,
            askPaste: askPaste
        )
    }

    func makeUIView(context: Context) -> TerminalContainerView {
        let container = TerminalContainerView()
        container.backgroundColor = Self.background
        let coordinator = context.coordinator
        coordinator.container = container
        coordinator.viewport.owner = coordinator
        let terminal = coordinator.terminal
        terminal.terminalDelegate = coordinator
        terminal.inputAccessoryView = nil
        container.onLayout = { [weak coordinator] size in coordinator?.containerLaidOut(size) }
        if model.reflow {
            terminal.isScrollEnabled = true
            terminal.showsVerticalScrollIndicator = true
            terminal.showsHorizontalScrollIndicator = false
            terminal.indicatorStyle = .white
            terminal.alwaysBounceVertical = true
            terminal.autoresizingMask = [.flexibleWidth, .flexibleHeight]
            terminal.frame = container.bounds
            container.addSubview(terminal)
            terminal.pinchGestureRecognizer?.isEnabled = false
            let pinch = UIPinchGestureRecognizer(
                target: coordinator,
                action: #selector(Coordinator.handlePinch(_:))
            )
            pinch.delegate = coordinator
            terminal.addGestureRecognizer(pinch)
            coordinator.scroll = nil
        } else {
            let scroll = UIScrollView()
            scroll.minimumZoomScale = 0.2
            scroll.maximumZoomScale = 4
            scroll.bouncesZoom = true
            scroll.showsHorizontalScrollIndicator = false
            scroll.showsVerticalScrollIndicator = true
            scroll.indicatorStyle = .white
            scroll.backgroundColor = Self.background
            scroll.delegate = coordinator
            scroll.autoresizingMask = [.flexibleWidth, .flexibleHeight]
            scroll.frame = container.bounds
            terminal.isScrollEnabled = false
            scroll.addSubview(terminal)
            container.addSubview(scroll)
            coordinator.scroll = scroll
        }
        let tap = UITapGestureRecognizer(
            target: coordinator,
            action: #selector(Coordinator.handleViewTap(_:))
        )
        tap.cancelsTouchesInView = false
        terminal.addGestureRecognizer(tap)
        coordinator.viewport.fitWidthAction = { [weak coordinator = context.coordinator] in
            coordinator?.fitWidth()
        }
        coordinator.viewport.readableAction = { [weak coordinator = context.coordinator] in
            coordinator?.readableSize()
        }
        coordinator.viewport.selectedTextAction = { [weak coordinator = context.coordinator] in
            coordinator?.selectedText()
        }
        coordinator.viewport.readTextAction = { [weak coordinator = context.coordinator] in
            coordinator?.readerContent() ?? .empty
        }
        coordinator.viewport.dismissKeyboardAction = { [weak coordinator = context.coordinator] in
            coordinator?.dismissKeyboard()
        }
        coordinator.viewport.toggleKeyboardAction = { [weak coordinator = context.coordinator] in
            coordinator?.toggleKeyboard()
        }
        coordinator.viewport.scrollUpAction = { [weak coordinator = context.coordinator] in
            coordinator?.scrollPage(up: true)
        }
        coordinator.viewport.scrollDownAction = { [weak coordinator = context.coordinator] in
            coordinator?.scrollPage(up: false)
        }
        model.bindSink(coordinator) { [weak coordinator = context.coordinator] action in
            coordinator?.apply(action)
        }
        return container
    }

    func updateUIView(_ container: TerminalContainerView, context: Context) {
        let coordinator = context.coordinator
        coordinator.container = container
        coordinator.adopt(model)
        coordinator.setTextScale(textScale)
        coordinator.terminal.allowsInput = model.state.controls
        coordinator.setReaderActive(readerActive)
        let bounds = model.reflow
            ? container.bounds.size
            : (coordinator.scroll?.bounds.size ?? container.bounds.size)
        if model.reflow {
            coordinator.reflowLayout(bounds: bounds)
        } else {
            coordinator.layout(rows: model.state.rows, cols: model.state.cols, bounds: bounds)
            coordinator.refreshFit(bounds: bounds)
        }
        coordinator.syncFocus()
    }

    static func dismantleUIView(_ container: TerminalContainerView, coordinator: Coordinator) {
        coordinator.stop()
        coordinator.model.unbindSink(coordinator)
        coordinator.viewport.detach(coordinator)
    }

    /// A terminal that never becomes first responder while the phone is in view mode.
    final class ControlledTerminalView: TerminalView {
        var allowsInput = false
        /// Desktop grid to keep while the view mode wraps the terminal in an
        /// outer panning scroll view. Nil in reflow: the grid follows bounds.
        var forcedGrid: (rows: Int, cols: Int)?

        /// Text that must follow the paste rules instead of typed-key input.
        var onPaste: ((String) -> Void)?

        /// The edit menu, Cmd+V and any other system paste. SwiftTerm's own
        /// paste sends the clipboard as typed keys, line breaks included.
        override func paste(_ sender: Any?) {
            guard allowsInput, let text = LocalPasteboard.string else { return }
            onPaste?(text)
        }

        /// SwiftTerm's copy would write to Universal Clipboard.
        override func copy(_ sender: Any?) {
            if let text = getSelection(), !text.isEmpty { LocalPasteboard.string = text }
            selectNone()
        }

        /// Keyboard text. Return is a single "\n"; longer text with a line
        /// break is a paste (clipboard suggestion, multi-line dictation).
        override func insertText(_ text: String) {
            guard PasteText.isPastedInput(text.utf8) else {
                super.insertText(text)
                return
            }
            // Drop composing text, which this text would have replaced.
            if markedTextRange != nil { setMarkedText(nil, selectedRange: NSRange(location: 0, length: 0)) }
            onPaste?(text)
        }

        override var canBecomeFirstResponder: Bool { allowsInput }

        override func becomeFirstResponder() -> Bool {
            allowsInput ? super.becomeFirstResponder() : false
        }

        /// SwiftTerm sizes its grid from the view bounds. Restore the
        /// computer's cols × rows after a layout without a soft reset.
        override func layoutSubviews() {
            super.layoutSubviews()
            guard let grid = forcedGrid else { return }
            let term = getTerminal()
            if term.cols != grid.cols || term.rows != grid.rows {
                term.resize(cols: grid.cols, rows: grid.rows)
                setNeedsDisplay(bounds)
            }
        }
    }

    @MainActor
    final class Coordinator: NSObject, UIScrollViewDelegate, TerminalViewDelegate, UIGestureRecognizerDelegate {
        private(set) var model: TerminalModel
        let bar: KeyBarState
        let viewport: TerminalViewport
        let terminal: ControlledTerminalView
        private let phoneSize: Binding<(rows: Int, cols: Int)?>
        weak var container: TerminalContainerView?
        weak var scroll: UIScrollView?
        private var shown: (rows: Int, cols: Int) = (0, 0)
        private var lastBounds = CGSize.zero
        private var scale: Double
        private let onScaleChange: (Double) -> Void
        private let onPinchPreview: (Double?) -> Void
        private var lastBell = Date.distantPast
        private let onReaderText: (ReaderContent) -> Void
        private let openLink: (String, String?) -> Void
        private let askPaste: (String) -> Void
        private var pinchStart: Double?
        private var lastFit: (rows: Int, cols: Int)?
        /// True while SwiftTerm processes terminal output. Query replies it
        /// emits from `send(source:data:)` must never become phone input.
        private var isFeeding = false
        private var readerActive = false
        private var readerScheduled = false
        private var readerDirty = false
        private var didAutoFocus = false

        init(
            model: TerminalModel,
            bar: KeyBarState,
            viewport: TerminalViewport,
            phoneSize: Binding<(rows: Int, cols: Int)?>,
            textScale: Double,
            readerActive: Bool,
            onScaleChange: @escaping (Double) -> Void,
            onPinchPreview: @escaping (Double?) -> Void,
            onReaderText: @escaping (ReaderContent) -> Void,
            openLink: @escaping (String, String?) -> Void,
            askPaste: @escaping (String) -> Void
        ) {
            self.model = model
            self.bar = bar
            self.viewport = viewport
            self.phoneSize = phoneSize
            self.readerActive = readerActive
            scale = model.reflow ? textScale : 1
            self.onScaleChange = onScaleChange
            self.onPinchPreview = onPinchPreview
            self.onReaderText = onReaderText
            self.openLink = openLink
            self.askPaste = askPaste
            terminal = ControlledTerminalView(
                frame: .zero,
                font: Self.font(model.reflow ? textScale : 1),
                options: TerminalOptions(scrollback: 10_000)
            )
            super.init()
            terminal.onPaste = askPaste
            terminal.nativeBackgroundColor = TerminalHost.background
            terminal.nativeForegroundColor = UIColor(red: 0.86, green: 0.91, blue: 0.96, alpha: 1)
            terminal.isScrollEnabled = false
            // A view made with the Reader already on has nothing to refresh
            // it from a change of `readerActive`.
            if readerActive { scheduleReaderRefresh() }
        }

        func stop() {
            readerActive = false
            readerDirty = false
        }

        /// Shows only `model`. SwiftUI can keep a representable's identity for
        /// another terminal model (a reopened stream or another session); the
        /// old model's output must not stay on screen or feed the Reader.
        func adopt(_ model: TerminalModel) {
            guard model !== self.model else { return }
            self.model.unbindSink(self)
            terminal.getTerminal().resetToInitialState()
            self.model = model
            model.bindSink(self) { [weak self] action in self?.apply(action) }
            terminal.allowsInput = model.state.controls
            // The view was laid out for the old model: drop its caches too.
            shown = (0, 0)
            lastBounds = .zero
            lastFit = nil
            terminal.forcedGrid = nil
            pinchStart = nil
            didAutoFocus = false
            bar.applicationCursor = false
            // A stream opened while it had no view gets its snapshot only
            // once it is shown and unpaused.
            model.setVisible(true)
            if readerActive { onReaderText(.empty) }
            scheduleReaderRefresh()
        }

        func gestureRecognizer(
            _ gestureRecognizer: UIGestureRecognizer,
            shouldRecognizeSimultaneouslyWith otherGestureRecognizer: UIGestureRecognizer
        ) -> Bool {
            true
        }

        func selectedText() -> String? {
            let selection = terminal.getSelection()?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
            return selection.isEmpty ? nil : selection
        }

        @objc func handleViewTap(_ gesture: UITapGestureRecognizer) {
            guard gesture.state == .ended, !terminal.allowsInput else { return }
            let point = gesture.location(in: terminal)
            let cols = max(1, terminal.getTerminal().cols)
            let rows = max(1, terminal.getTerminal().rows)
            let col = min(cols - 1, max(0, Int(point.x * CGFloat(cols) / max(terminal.bounds.width, 1))))
            let row = min(rows - 1, max(0, Int(point.y * CGFloat(rows) / max(terminal.bounds.height, 1))))
            let position = Position(col: col, row: row)
            if let explicit = terminal.getTerminal().link(at: .screen(position), mode: .explicitOnly), !explicit.isEmpty {
                openLink(explicit, explicitText(atScreen: position) ?? "")
            } else if let link = terminal.getTerminal().link(at: .screen(position), mode: .explicitAndImplicit), !link.isEmpty {
                openLink(link, nil)
            }
        }

        /// The visible text of the OSC 8 link at a screen cell: the run of
        /// cells on that row carrying the same hyperlink payload.
        private func explicitText(atScreen position: Position) -> String? {
            guard let line = terminal.getTerminal().getLine(row: position.row),
                  position.col < line.count,
                  let payload = line[position.col].getPayload() as? String
            else { return nil }
            var start = position.col
            while start > 0, line[start - 1].getPayload() as? String == payload { start -= 1 }
            var end = position.col + 1
            while end < line.count, line[end].getPayload() as? String == payload { end += 1 }
            return line.translateToString(startCol: start, endCol: end, skipNullCellsFollowingWide: true)
        }

        /// SwiftTerm's own tap does not say which cells were tapped. Scans the
        /// screen for OSC 8 runs with this target and returns a run's visible
        /// text, preferring one that does not match the target. Without a run
        /// it is nil only when the target itself is visible (an implicit
        /// link); else "" so the app asks before it opens the link.
        private func explicitText(forTarget target: String) -> String? {
            let term = terminal.getTerminal()
            var found: String?
            var screen: [String] = []
            for row in 0..<term.rows {
                guard let line = term.getLine(row: row) else { continue }
                screen.append(line.translateToString(skipNullCellsFollowingWide: true))
                var col = 0
                while col < line.count {
                    guard let payload = line[col].getPayload() as? String,
                          LinkRouter.payload(payload, reports: target)
                    else { col += 1; continue }
                    var end = col + 1
                    while end < line.count, line[end].getPayload() as? String == payload { end += 1 }
                    let shown = line.translateToString(startCol: col, endCol: end, skipNullCellsFollowingWide: true)
                    if !LinkRouter.terminalText(shown, matches: target) { return shown }
                    found = shown
                    col = end
                }
            }
            return found ?? LinkRouter.unexplainedText(target: target, screen: screen)
        }

        private static func font(_ scale: Double) -> UIFont {
            UIFont.monospacedSystemFont(
                ofSize: CGFloat(TerminalTextScale.baseFont * scale),
                weight: .regular
            )
        }

        func setTextScale(_ value: Double) {
            let value = model.reflow ? value : 1
            guard value != scale else { return }
            scale = value
            terminal.font = Self.font(value)
            terminal.setNeedsDisplay()
        }

        @objc func handlePinch(_ gesture: UIPinchGestureRecognizer) {
            guard model.reflow else { return }
            switch gesture.state {
            case .began:
                pinchStart = scale
            case .changed:
                // Live preview: scale the drawn text and show the size the
                // pinch would pick; the PTY resizes once, when it ends.
                guard let start = pinchStart else { return }
                let raw = start * Double(gesture.scale)
                let ratio = CGFloat(min(max(raw, 0.6), 2.4) / max(scale, 0.01))
                terminal.transform = CGAffineTransform(scaleX: ratio, y: ratio)
                onPinchPreview(TerminalTextScale.snapped(raw))
            case .ended:
                terminal.transform = .identity
                onPinchPreview(nil)
                guard let start = pinchStart else { return }
                pinchStart = nil
                let target = TerminalTextScale.snapped(start * Double(gesture.scale))
                if target != scale {
                    onScaleChange(target)
                }
            case .cancelled, .failed:
                terminal.transform = .identity
                onPinchPreview(nil)
                pinchStart = nil
            default:
                break
            }
        }

        func dismissKeyboard() {
            if terminal.isFirstResponder { terminal.resignFirstResponder() }
        }

        func toggleKeyboard() {
            guard model.state.controls, !readerActive else { return }
            if terminal.isFirstResponder {
                terminal.resignFirstResponder()
            } else {
                didAutoFocus = true
                _ = terminal.becomeFirstResponder()
            }
        }

        /// One page of terminal history up or down. In an alternate-screen app
        /// (vim, agent TUIs) Full control sends Page Up/Down so the app can
        /// scroll its own view; view mode never sends input.
        func scrollPage(up: Bool) {
            let term = terminal.getTerminal()
            if term.isCurrentBufferAlternate {
                guard model.state.controls else { return }
                if up {
                    terminal.pageUp()
                } else {
                    terminal.pageDown()
                }
                return
            }
            let page = max(1, term.rows - 1)
            if up {
                terminal.scrollUp(lines: page)
            } else {
                terminal.scrollDown(lines: page)
            }
        }

        private var cell: CGSize {
            let font = terminal.font
            let width = ("W" as NSString).size(withAttributes: [.font: font]).width
            return CGSize(width: max(1, width), height: max(1, ceil(font.lineHeight)))
        }

        private var fitScale: CGFloat {
            guard let scroll, terminal.frame.width > 0 else { return 1 }
            return min(1, scroll.bounds.width / terminal.frame.width)
        }

        /// Container size changed (keyboard, rotation): update layout and fit.
        func containerLaidOut(_ size: CGSize) {
            guard size.width > 0, size.height > 0 else { return }
            DispatchQueue.main.async { [weak self] in
                guard let self else { return }
                if self.model.reflow {
                    self.reflowLayout(bounds: size)
                } else {
                    let bounds = self.scroll?.bounds.size ?? size
                    self.layout(rows: self.model.state.rows, cols: self.model.state.cols, bounds: bounds)
                    self.refreshFit(bounds: bounds)
                }
            }
        }

        /// Reflow: the terminal fills the phone container and SwiftTerm handles
        /// its own scrollback. Only the fitted terminal grid is reported to the PTY.
        func reflowLayout(bounds: CGSize) {
            guard bounds.width > 0, bounds.height > 0 else { return }
            if terminal.frame.size != bounds {
                terminal.frame = CGRect(origin: .zero, size: bounds)
            }
            terminal.setNeedsLayout()
            terminal.layoutIfNeeded()
            let term = terminal.getTerminal()
            let fit = (rows: max(4, term.rows), cols: max(10, term.cols))
            guard fitChanged(to: fit) else { return }
            record(fit: fit)
            if phoneSize.wrappedValue?.rows != fit.rows || phoneSize.wrappedValue?.cols != fit.cols {
                DispatchQueue.main.async { [phoneSize] in phoneSize.wrappedValue = fit }
            }
            model.requestResize(rows: fit.rows, cols: fit.cols)
        }

        /// Sizes the desktop-grid terminal inside the panning/zooming scroll view.
        func layout(rows: Int, cols: Int, bounds: CGSize) {
            guard let scroll, bounds.width > 0, bounds.height > 0 else { return }
            let wasAtBottom = lastBounds.height == 0 ||
                scroll.contentOffset.y + lastBounds.height >= terminal.frame.height * scroll.zoomScale - 28
            let gridChanged = shown.rows != rows || shown.cols != cols
            let size = CGSize(width: cell.width * CGFloat(cols), height: cell.height * CGFloat(rows))
            if gridChanged || terminal.frame.size != size {
                shown = (rows, cols)
                terminal.forcedGrid = (rows: rows, cols: cols)
                terminal.frame = CGRect(origin: .zero, size: size)
                terminal.resize(cols: cols, rows: rows)
                scroll.zoomScale = 1
                scroll.contentSize = size
                scroll.contentOffset = .zero
                scrollToBottom()
            }
            if bounds != lastBounds {
                lastBounds = bounds
                if wasAtBottom || gridChanged { scrollToBottom() }
            }
        }

        func refreshFit(bounds: CGSize) {
            guard bounds.width > 0, bounds.height > 0 else { return }
            let fit = fittingSize(in: bounds)
            if fitChanged(to: fit) {
                record(fit: fit)
                if phoneSize.wrappedValue?.rows != fit.rows || phoneSize.wrappedValue?.cols != fit.cols {
                    DispatchQueue.main.async { [phoneSize] in phoneSize.wrappedValue = fit }
                }
                if model.reflow {
                    model.requestResize(rows: fit.rows, cols: fit.cols)
                }
            }
        }

        func setReaderActive(_ active: Bool) {
            guard active != readerActive else { return }
            readerActive = active
            if active {
                dismissKeyboard()
                scheduleReaderRefresh()
            } else {
                readerDirty = false
                didAutoFocus = false
            }
        }

        private func scheduleReaderRefresh() {
            readerDirty = true
            guard readerActive, !readerScheduled else { return }
            readerScheduled = true
            Task { @MainActor [weak self] in
                try? await Task.sleep(for: .milliseconds(220))
                guard let self else { return }
                self.readerScheduled = false
                guard self.readerActive, self.readerDirty else { return }
                self.readerDirty = false
                self.onReaderText(self.readerContent())
                if self.readerDirty { self.scheduleReaderRefresh() }
            }
        }

        func readableSize() {
            guard !model.reflow, let scroll else { return }
            applyZoom(1)
            scroll.contentOffset = CGPoint(x: 0, y: max(0, terminal.frame.height - scroll.bounds.height))
        }

        func fitWidth() {
            guard !model.reflow, let scroll else { return }
            let scale = max(scroll.minimumZoomScale, fitScale)
            applyZoom(scale)
            scroll.contentOffset = CGPoint(x: 0, y: max(0, terminal.frame.height * scale - scroll.bounds.height))
        }

        private func applyZoom(_ scale: CGFloat) {
            guard let scroll else { return }
            scroll.setZoomScale(scale, animated: false)
            scroll.contentSize = CGSize(
                width: terminal.frame.width * scale,
                height: terminal.frame.height * scale
            )
        }

        private func scrollToBottom() {
            guard let scroll else { return }
            let height = terminal.frame.height * scroll.zoomScale
            let y = max(0, height - scroll.bounds.height)
            scroll.setContentOffset(CGPoint(x: scroll.contentOffset.x, y: y), animated: false)
        }

        func fittingSize(in bounds: CGSize) -> (rows: Int, cols: Int) {
            let cols = max(10, Int(bounds.width / max(cell.width, 1)))
            let rows = max(4, Int(bounds.height / max(cell.height, 1)))
            return (rows, cols)
        }

        /// True only when the fitted grid changed, so SwiftUI updates do not
        /// repeat the same PTY resize.
        func fitChanged(to fit: (rows: Int, cols: Int)) -> Bool {
            guard let lastFit else { return true }
            return lastFit.rows != fit.rows || lastFit.cols != fit.cols
        }

        func record(fit: (rows: Int, cols: Int)) {
            lastFit = fit
        }

        func syncFocus() {
            guard model.state.controls, !readerActive else {
                if terminal.isFirstResponder { terminal.resignFirstResponder() }
                return
            }
            guard !didAutoFocus else { return }
            didAutoFocus = true
            guard !terminal.isFirstResponder else { return }
            Task { @MainActor [weak self] in
                guard let self, self.model.state.controls, !self.readerActive,
                      !self.terminal.isFirstResponder else { return }
                _ = self.terminal.becomeFirstResponder()
            }
        }

        func apply(_ action: TerminalAction) {
            switch action {
            case .reset:
                terminal.getTerminal().resetToInitialState()
                scheduleReaderRefresh()
            case let .feed(data):
                isFeeding = true
                defer { isFeeding = false }
                terminal.feed(byteArray: ArraySlice([UInt8](data)))
                bar.applicationCursor = terminal.getTerminal().applicationCursor
                scheduleReaderRefresh()
            case .ack, .resync:
                break
            }
        }

        func viewForZooming(in scrollView: UIScrollView) -> UIView? {
            model.reflow ? nil : terminal
        }

        // MARK: TerminalViewDelegate

        func send(source: TerminalView, data: ArraySlice<UInt8>) {
            // Query replies emitted while feeding output are not user input.
            guard source === terminal, !isFeeding, model.state.controls else { return }
            // SwiftTerm's text replacement (suggestions, dictation) sends its
            // text here without `insertText`.
            if PasteText.isPastedInput(data) {
                askPaste(String(decoding: data, as: UTF8.self))
                return
            }
            var bytes = Data(data)
            if bar.ctrlLatched {
                bytes = ControlKey.apply(bytes)
                bar.ctrlLatched = false
            }
            model.type(bytes)
        }

        // The phone never resizes from layout: only Resize to phone does.
        func sizeChanged(source: TerminalView, newCols: Int, newRows: Int) {}
        func setTerminalTitle(source: TerminalView, title: String) {}
        func hostCurrentDirectoryUpdate(source: TerminalView, directory: String?) {}
        func scrolled(source: TerminalView, position: Double) {}
        func requestOpenLink(source: TerminalView, link: String, params: [String: String]) {
            if link.lowercased().hasPrefix("terminator-mark:") { return }
            openLink(link, explicitText(forTarget: link))
        }
        /// A bell taps the phone, at most once a second, only while the
        /// terminal is on screen.
        func bell(source: TerminalView) {
            guard !readerActive, Date().timeIntervalSince(lastBell) > 1 else { return }
            lastBell = Date()
            UINotificationFeedbackGenerator().notificationOccurred(.warning)
        }
        func clipboardCopy(source: TerminalView, content: Data) {
            guard let text = TerminalClipboardPolicy.text(
                content: content,
                fullControl: model.state.controls,
                optedIn: TerminalClipboardPolicy.isOptedIn
            ) else { return }
            LocalPasteboard.string = text
        }
        func clipboardRead(source: TerminalView) -> Data? { nil }
        func iTermContent(source: TerminalView, content: ArraySlice<UInt8>) {}
        func rangeChanged(source: TerminalView, startY: Int, endY: Int) {}
    }
}
