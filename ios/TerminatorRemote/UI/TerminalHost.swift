import SwiftTerm
import SwiftUI
import UIKit

/// SwiftTerm's `TerminalView` in a zooming scroll view. The terminal keeps
/// the computer's size (cols × rows): pinch zooms, drag pans, a double tap
/// fits the width. Keys go to the model only in Full control.
struct TerminalHost: UIViewRepresentable {
    @ObservedObject var model: TerminalModel
    @ObservedObject var bar: KeyBarState
    /// The cols × rows that fit the phone screen at the current font (for Fit to phone).
    @Binding var phoneSize: (rows: Int, cols: Int)?

    func makeCoordinator() -> Coordinator {
        Coordinator(model: model, bar: bar)
    }

    func makeUIView(context: Context) -> UIScrollView {
        let scroll = UIScrollView()
        scroll.minimumZoomScale = 0.25
        scroll.maximumZoomScale = 4
        scroll.delegate = context.coordinator
        scroll.backgroundColor = .black
        let terminal = context.coordinator.terminal
        terminal.terminalDelegate = context.coordinator
        terminal.inputAccessoryView = nil
        scroll.addSubview(terminal)
        let tap = UITapGestureRecognizer(target: context.coordinator, action: #selector(Coordinator.fitWidth))
        tap.numberOfTapsRequired = 2
        scroll.addGestureRecognizer(tap)
        context.coordinator.scroll = scroll
        model.sink = { [weak coordinator = context.coordinator] action in coordinator?.apply(action) }
        return scroll
    }

    func updateUIView(_ scroll: UIScrollView, context: Context) {
        let coordinator = context.coordinator
        coordinator.layout(rows: model.state.rows, cols: model.state.cols)
        if model.state.controls {
            if !coordinator.terminal.isFirstResponder { coordinator.terminal.becomeFirstResponder() }
        } else if coordinator.terminal.isFirstResponder {
            coordinator.terminal.resignFirstResponder()
        }
        let fit = coordinator.fittingSize(in: scroll.bounds.size)
        if phoneSize?.rows != fit.rows || phoneSize?.cols != fit.cols {
            DispatchQueue.main.async { phoneSize = fit }
        }
    }

    static func dismantleUIView(_ scroll: UIScrollView, coordinator: Coordinator) {
        coordinator.model.sink = nil
    }

    @MainActor
    final class Coordinator: NSObject, UIScrollViewDelegate, TerminalViewDelegate {
        let model: TerminalModel
        let bar: KeyBarState
        let terminal = TerminalView(frame: CGRect(x: 0, y: 0, width: 640, height: 480))
        weak var scroll: UIScrollView?
        private var shown: (rows: Int, cols: Int) = (0, 0)

        init(model: TerminalModel, bar: KeyBarState) {
            self.model = model
            self.bar = bar
        }

        private var cell: CGSize {
            let font = terminal.font
            let width = ("W" as NSString).size(withAttributes: [.font: font]).width
            return CGSize(width: ceil(width), height: ceil(font.lineHeight))
        }

        /// Sizes the view so the terminal has exactly the computer's cols × rows.
        func layout(rows: Int, cols: Int) {
            guard shown.rows != rows || shown.cols != cols else { return }
            shown = (rows, cols)
            terminal.frame = CGRect(x: 0, y: 0, width: cell.width * CGFloat(cols), height: cell.height * CGFloat(rows))
            terminal.resize(cols: cols, rows: rows)
            scroll?.contentSize = terminal.frame.size
            fitWidth()
        }

        func fittingSize(in bounds: CGSize) -> (rows: Int, cols: Int) {
            let cols = max(10, Int(bounds.width / max(cell.width, 1)))
            let rows = max(4, Int(bounds.height / max(cell.height, 1)))
            return (rows, cols)
        }

        @objc func fitWidth() {
            guard let scroll, terminal.frame.width > 0 else { return }
            scroll.zoomScale = min(1, scroll.bounds.width / (terminal.frame.width / scroll.zoomScale))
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

        // The phone never resizes from layout: only Fit to phone does.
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
