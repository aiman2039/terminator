import SwiftTerm
import SwiftUI
import UIKit

/// Viewport actions the terminal screen menu can trigger.
final class TerminalViewport: ObservableObject {
    fileprivate var fitWidthAction: (() -> Void)?
    fileprivate var readableAction: (() -> Void)?
    fileprivate var selectedTextAction: (() -> String?)?
    fileprivate var readTextAction: (() -> String)?

    func fitWidth() { fitWidthAction?() }
    func readable() { readableAction?() }
    func selectedText() -> String? { selectedTextAction?() }
    func readText() -> String { readTextAction?() ?? "" }

    fileprivate func detach() {
        fitWidthAction = nil
        readableAction = nil
        selectedTextAction = nil
        readTextAction = nil
    }
}

/// SwiftTerm's `TerminalView` in a panning/zooming scroll view. With reflow
/// the terminal text scale drives the font size and the phone resizes the
/// PTY to fit the screen (pinch snaps to the saved presets). Older daemons
/// fall back to the computer's cols × rows with Fit width and Readable size.
struct TerminalHost: UIViewRepresentable {
    @ObservedObject var model: TerminalModel
    @ObservedObject var bar: KeyBarState
    @ObservedObject var viewport: TerminalViewport
    /// The cols × rows that fit the phone screen at the current font.
    @Binding var phoneSize: (rows: Int, cols: Int)?
    let textScale: Double
    let onScaleChange: (Double) -> Void
    let openLink: (String) -> Void

    static let background = UIColor(red: 0.043, green: 0.063, blue: 0.09, alpha: 1)

    func makeCoordinator() -> Coordinator {
        Coordinator(
            model: model,
            bar: bar,
            viewport: viewport,
            textScale: textScale,
            onScaleChange: onScaleChange,
            openLink: openLink
        )
    }

    func makeUIView(context: Context) -> UIScrollView {
        let scroll = UIScrollView()
        scroll.minimumZoomScale = 0.2
        scroll.maximumZoomScale = 4
        scroll.bouncesZoom = !model.reflow
        scroll.showsHorizontalScrollIndicator = false
        scroll.showsVerticalScrollIndicator = true
        scroll.indicatorStyle = .white
        scroll.backgroundColor = Self.background
        scroll.delegate = context.coordinator
        let terminal = context.coordinator.terminal
        terminal.terminalDelegate = context.coordinator
        terminal.inputAccessoryView = nil
        scroll.addSubview(terminal)
        if model.reflow {
            scroll.pinchGestureRecognizer?.isEnabled = false
            let pinch = UIPinchGestureRecognizer(
                target: context.coordinator,
                action: #selector(Coordinator.handlePinch(_:))
            )
            scroll.addGestureRecognizer(pinch)
        }
        context.coordinator.scroll = scroll
        context.coordinator.viewport.fitWidthAction = { [weak coordinator = context.coordinator] in
            coordinator?.fitWidth()
        }
        context.coordinator.viewport.readableAction = { [weak coordinator = context.coordinator] in
            coordinator?.readableSize()
        }
        context.coordinator.viewport.selectedTextAction = { [weak coordinator = context.coordinator] in
            coordinator?.selectedText()
        }
        let tap = UITapGestureRecognizer(
            target: context.coordinator,
            action: #selector(Coordinator.handleViewTap(_:))
        )
        tap.cancelsTouchesInView = false
        terminal.addGestureRecognizer(tap)
        context.coordinator.viewport.readTextAction = { [weak coordinator = context.coordinator] in
            coordinator?.screenText() ?? ""
        }
        model.sink = { [weak coordinator = context.coordinator] action in coordinator?.apply(action) }
        return scroll
    }

    func updateUIView(_ scroll: UIScrollView, context: Context) {
        let coordinator = context.coordinator
        coordinator.setTextScale(textScale)
        coordinator.terminal.allowsInput = model.state.controls
        coordinator.layout(rows: model.state.rows, cols: model.state.cols, bounds: scroll.bounds.size)
        coordinator.syncFocus()
        let fit = coordinator.fittingSize(in: scroll.bounds.size)
        if coordinator.fitChanged(to: fit) {
            coordinator.record(fit: fit)
            if phoneSize?.rows != fit.rows || phoneSize?.cols != fit.cols {
                DispatchQueue.main.async { phoneSize = fit }
            }
            if model.reflow {
                model.requestResize(rows: fit.rows, cols: fit.cols)
            }
        }
    }

    static func dismantleUIView(_ scroll: UIScrollView, coordinator: Coordinator) {
        coordinator.model.sink = nil
        coordinator.viewport.detach()
    }

    /// A terminal that never becomes first responder while the phone is in view mode.
    final class ControlledTerminalView: TerminalView {
        var allowsInput = false
        var forcedGrid: (rows: Int, cols: Int)?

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
    final class Coordinator: NSObject, UIScrollViewDelegate, TerminalViewDelegate {
        let model: TerminalModel
        let bar: KeyBarState
        let viewport: TerminalViewport
        let terminal: ControlledTerminalView
        weak var scroll: UIScrollView?
        private var shown: (rows: Int, cols: Int) = (0, 0)
        private var lastBounds = CGSize.zero
        private var scale: Double
        private let onScaleChange: (Double) -> Void
        private let openLink: (String) -> Void
        private var pinchStart: Double?
        private var lastFit: (rows: Int, cols: Int)?
        /// True while SwiftTerm processes terminal output. Query replies it
        /// emits from `send(source:data:)` must never become phone input.
        private var isFeeding = false

        init(
            model: TerminalModel,
            bar: KeyBarState,
            viewport: TerminalViewport,
            textScale: Double,
            onScaleChange: @escaping (Double) -> Void,
            openLink: @escaping (String) -> Void
        ) {
            self.model = model
            self.bar = bar
            self.viewport = viewport
            scale = model.reflow ? textScale : 1
            self.onScaleChange = onScaleChange
            self.openLink = openLink
            terminal = ControlledTerminalView(
                frame: .zero,
                font: Self.font(model.reflow ? textScale : 1)
            )
            super.init()
            terminal.nativeBackgroundColor = TerminalHost.background
            terminal.nativeForegroundColor = UIColor(red: 0.86, green: 0.91, blue: 0.96, alpha: 1)
            terminal.isScrollEnabled = false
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
            if let link = terminal.getTerminal().link(
                at: .screen(Position(col: col, row: row)),
                mode: .explicitAndImplicit
            ), !link.isEmpty {
                openLink(link)
            }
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
            case .ended:
                guard let start = pinchStart else { return }
                pinchStart = nil
                let target = TerminalTextScale.snapped(start * Double(gesture.scale))
                if target != scale {
                    onScaleChange(target)
                }
            case .cancelled:
                pinchStart = nil
            default:
                break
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

        /// Sizes the terminal so it has exactly the computer's cols × rows.
        func layout(rows: Int, cols: Int, bounds: CGSize) {
            guard let scroll, bounds.width > 0, bounds.height > 0 else { return }
            let wasAtBottom = lastBounds.height == 0 ||
                scroll.contentOffset.y + lastBounds.height >= terminal.frame.height * scroll.zoomScale - 28
            let gridChanged = shown.rows != rows || shown.cols != cols
            if gridChanged || terminal.frame.size != CGSize(width: cell.width * CGFloat(cols), height: cell.height * CGFloat(rows)) {
                shown = (rows, cols)
                let size = CGSize(width: cell.width * CGFloat(cols), height: cell.height * CGFloat(rows))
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

        /// Visible terminal text without ANSI cells, for the native text view.
        func screenText() -> String {
            let term = terminal.getTerminal()
            var lines: [String] = []
            for row in 0..<term.rows {
                guard let line = term.getLine(row: row) else { break }
                let text = line.translateToString(
                    trimRight: true,
                    skipNullCellsFollowingWide: true,
                    characterProvider: { term.getCharacter(for: $0) }
                )
                lines.append(text.replacingOccurrences(of: "\u{0}", with: " "))
            }
            while let last = lines.last,
                  last.trimmingCharacters(in: .whitespaces).isEmpty {
                lines.removeLast()
            }
            return lines.joined(separator: "\n")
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
            guard model.state.controls else {
                if terminal.isFirstResponder { terminal.resignFirstResponder() }
                return
            }
            guard !terminal.isFirstResponder else { return }
            Task { @MainActor [weak self] in
                guard let self, self.model.state.controls, !self.terminal.isFirstResponder else { return }
                _ = self.terminal.becomeFirstResponder()
            }
        }

        func apply(_ action: TerminalAction) {
            switch action {
            case .reset:
                terminal.getTerminal().resetToInitialState()
            case let .feed(data):
                isFeeding = true
                defer { isFeeding = false }
                terminal.feed(byteArray: ArraySlice([UInt8](data)))
                bar.applicationCursor = terminal.getTerminal().applicationCursor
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
            openLink(link)
        }
        func bell(source: TerminalView) {}
        func clipboardCopy(source: TerminalView, content: Data) {
            guard let text = TerminalClipboardPolicy.text(
                content: content,
                fullControl: model.state.controls,
                optedIn: TerminalClipboardPolicy.isOptedIn
            ) else { return }
            UIPasteboard.general.setItems(
                [[UIPasteboard.typeAutomatic: text]],
                options: [UIPasteboard.OptionsKey.localOnly: true]
            )
        }
        func clipboardRead(source: TerminalView) -> Data? { nil }
        func iTermContent(source: TerminalView, content: ArraySlice<UInt8>) {}
        func rangeChanged(source: TerminalView, startY: Int, endY: Int) {}
    }
}
