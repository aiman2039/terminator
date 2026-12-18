import SwiftTerm
import SwiftUI
import UIKit

/// Viewport actions the terminal screen menu can trigger.
final class TerminalViewport: ObservableObject {
    fileprivate var fitWidthAction: (() -> Void)?
    fileprivate var readableAction: (() -> Void)?

    func fitWidth() { fitWidthAction?() }
    func readable() { readableAction?() }

    fileprivate func detach() {
        fitWidthAction = nil
        readableAction = nil
    }
}

/// SwiftTerm's `TerminalView` in a panning/zooming scroll view. The terminal
/// keeps the computer's cols × rows at a readable 13 pt font. It starts at
/// readable size with panning, and pinch zooms. `Fit width` is an explicit
/// menu action. Keys go to the model only in Full control.
struct TerminalHost: UIViewRepresentable {
    @ObservedObject var model: TerminalModel
    @ObservedObject var bar: KeyBarState
    @ObservedObject var viewport: TerminalViewport
    /// The cols × rows that fit the phone screen at the readable font (for Resize to phone).
    @Binding var phoneSize: (rows: Int, cols: Int)?

    static let fontSize: CGFloat = 13
    static let background = UIColor(red: 0.043, green: 0.063, blue: 0.09, alpha: 1)

    func makeCoordinator() -> Coordinator {
        Coordinator(model: model, bar: bar, viewport: viewport)
    }

    func makeUIView(context: Context) -> UIScrollView {
        let scroll = UIScrollView()
        scroll.minimumZoomScale = 0.2
        scroll.maximumZoomScale = 4
        scroll.bouncesZoom = true
        scroll.showsHorizontalScrollIndicator = false
        scroll.showsVerticalScrollIndicator = true
        scroll.indicatorStyle = .white
        scroll.backgroundColor = Self.background
        scroll.delegate = context.coordinator
        let terminal = context.coordinator.terminal
        terminal.terminalDelegate = context.coordinator
        terminal.inputAccessoryView = nil
        scroll.addSubview(terminal)
        context.coordinator.scroll = scroll
        context.coordinator.viewport.fitWidthAction = { [weak coordinator = context.coordinator] in
            coordinator?.fitWidth()
        }
        context.coordinator.viewport.readableAction = { [weak coordinator = context.coordinator] in
            coordinator?.readableSize()
        }
        model.sink = { [weak coordinator = context.coordinator] action in coordinator?.apply(action) }
        return scroll
    }

    func updateUIView(_ scroll: UIScrollView, context: Context) {
        let coordinator = context.coordinator
        coordinator.terminal.allowsInput = model.state.controls
        coordinator.layout(rows: model.state.rows, cols: model.state.cols, bounds: scroll.bounds.size)
        coordinator.syncFocus()
        let fit = coordinator.fittingSize(in: scroll.bounds.size)
        if phoneSize?.rows != fit.rows || phoneSize?.cols != fit.cols {
            DispatchQueue.main.async { phoneSize = fit }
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

        init(model: TerminalModel, bar: KeyBarState, viewport: TerminalViewport) {
            self.model = model
            self.bar = bar
            self.viewport = viewport
            terminal = ControlledTerminalView(
                frame: .zero,
                font: UIFont.monospacedSystemFont(ofSize: TerminalHost.fontSize, weight: .regular)
            )
            super.init()
            terminal.nativeBackgroundColor = TerminalHost.background
            terminal.nativeForegroundColor = UIColor(red: 0.86, green: 0.91, blue: 0.96, alpha: 1)
            terminal.isScrollEnabled = false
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

        func readableSize() {
            guard let scroll else { return }
            applyZoom(1)
            scroll.contentOffset = CGPoint(x: 0, y: max(0, terminal.frame.height - scroll.bounds.height))
        }

        func fitWidth() {
            guard let scroll else { return }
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
                terminal.feed(byteArray: ArraySlice([UInt8](data)))
                bar.applicationCursor = terminal.getTerminal().applicationCursor
            case .ack, .resync:
                break
            }
        }

        func viewForZooming(in scrollView: UIScrollView) -> UIView? {
            terminal
        }

        // MARK: TerminalViewDelegate

        func send(source: TerminalView, data: ArraySlice<UInt8>) {
            guard model.state.controls else { return }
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
        func requestOpenLink(source: TerminalView, link: String, params: [String: String]) {}
        func bell(source: TerminalView) {}
        func clipboardCopy(source: TerminalView, content: Data) {
            UIPasteboard.general.string = String(decoding: content, as: UTF8.self)
        }
        func iTermContent(source: TerminalView, content: ArraySlice<UInt8>) {}
        func rangeChanged(source: TerminalView, startY: Int, endY: Int) {}
    }
}
