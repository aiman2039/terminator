import SwiftUI
import UIKit

/// A live terminal. View mode is read only (zoom, pan, fit width). Full
/// control adds the keyboard, the key bar, paste and Fit to phone.
struct TerminalScreen: View {
    @ObservedObject var model: TerminalModel
    let takeControl: () -> Void
    @StateObject private var bar = KeyBarState()
    @State private var pasteText: String?
    @State private var error: String?
    @State private var phoneSize: (rows: Int, cols: Int)?

    var body: some View {
        VStack(spacing: 0) {
            banner
            TerminalHost(model: model, bar: bar, phoneSize: $phoneSize)
            if model.state.controls {
                KeyBar(bar: bar) { key in send(key) }
            }
            controls
        }
        .onAppear { model.setVisible(true) }
        .onDisappear { model.setVisible(false) }
        .confirmationDialog(
            "Paste more than one line?",
            isPresented: Binding(get: { pasteText != nil }, set: { if !$0 { pasteText = nil } }),
            titleVisibility: .visible
        ) {
            Button("Paste") { if let text = pasteText { paste(text) } }
        } message: {
            Text("Each line can run as a command. Enter is not added.")
        }
    }

    @ViewBuilder private var banner: some View {
        if let ended = model.state.ended {
            Text(TermErrorText.ended(ended)).font(.footnote).padding(6).frame(maxWidth: .infinity).background(.orange.opacity(0.2))
        } else if let error {
            Text(error).font(.footnote).padding(6).frame(maxWidth: .infinity).background(.red.opacity(0.15))
        }
    }

    private var controls: some View {
        HStack {
            if model.state.controls {
                Button("Paste", systemImage: "doc.on.clipboard") { askPaste() }
                Button("Fit to phone", systemImage: "arrow.up.left.and.arrow.down.right") { fit() }
                    .disabled(!model.state.canResize || phoneSize == nil)
            } else if model.state.ended == nil, !model.session.viewOnly {
                Button("Take control", systemImage: "hand.tap") { takeControl() }
            }
            Spacer()
            Text("\(model.state.cols)×\(model.state.rows)").font(.caption).foregroundStyle(.secondary)
        }
        .labelStyle(.iconOnly)
        .padding(.horizontal)
        .padding(.vertical, 6)
        .background(.bar)
    }

    private func send(_ key: BarKey) {
        if key == .control {
            bar.ctrlLatched.toggle()
        } else if let bytes = key.bytes(applicationCursor: bar.applicationCursor) {
            model.type(bytes)
        }
    }

    private func askPaste() {
        guard let text = UIPasteboard.general.string, PasteText.fits(text) else { return }
        if PasteText.isMultiLine(text) { pasteText = text } else { paste(text) }
    }

    private func paste(_ text: String) {
        pasteText = nil
        Task {
            do { try await model.paste(text) } catch { self.error = RemoteError.describe(error) }
        }
    }

    private func fit() {
        guard let size = phoneSize else { return }
        Task {
            do { try await model.resize(rows: size.rows, cols: size.cols) } catch { self.error = RemoteError.describe(error) }
        }
    }
}

/// Shared state of the key bar and the terminal view.
@MainActor
final class KeyBarState: ObservableObject {
    /// The next typed character is sent with Ctrl.
    @Published var ctrlLatched = false
    /// The program asked for application cursor keys.
    var applicationCursor = false
}

/// Esc, Tab, Ctrl, arrows, Ctrl-C and a few symbols, above the keyboard.
struct KeyBar: View {
    @ObservedObject var bar: KeyBarState
    let press: (BarKey) -> Void

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 6) {
                ForEach(BarKey.allCases) { key in
                    Button(key.rawValue) { press(key) }
                        .buttonStyle(.bordered)
                        .tint(key == .control && bar.ctrlLatched ? .accentColor : .secondary)
                        .font(.system(.callout, design: .monospaced))
                }
            }
            .padding(.horizontal, 8)
            .padding(.vertical, 4)
        }
        .background(.bar)
    }
}
