import SwiftUI
import UIKit

/// A live terminal. View mode is read only (pan, pinch, fit width). Full
/// control adds the keyboard, the key bar, Paste and Resize to phone.
struct TerminalScreen: View {
    @ObservedObject var model: TerminalModel
    let host: HostClient
    let canTakeControl: Bool
    let takeControl: () -> Void
    @EnvironmentObject private var links: LinkCoordinator
    @StateObject private var bar = KeyBarState()
    @StateObject private var viewport = TerminalViewport()
    @State private var pasteText: String?
    @State private var error: String?
    @State private var phoneSize: (rows: Int, cols: Int)?
    @State private var textScale = TerminalTextScale.load()
    @State private var readText = ""
    @State private var showReadText = false

    var body: some View {
        VStack(spacing: 0) {
            banner
            if !model.state.controls {
                accessBanner
            }
            TerminalHost(
                model: model,
                bar: bar,
                viewport: viewport,
                phoneSize: $phoneSize,
                textScale: textScale,
                onScaleChange: setTextScale,
                openLink: handleLink
            )
            .id(model.id)
            if model.state.controls {
                KeyBar(bar: bar) { key in send(key) }
            }
        }
        .background(Color(red: 0.043, green: 0.063, blue: 0.09))
        .toolbar {
            ToolbarItemGroup(placement: .topBarTrailing) {
                actionsMenu
            }
        }
        .onAppear { model.setVisible(true) }
        .onDisappear { model.setVisible(false) }
        .sheet(isPresented: $showReadText, onDismiss: { readText = "" }) {
            TerminalTextSheet(text: readText)
        }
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
            Text(TermErrorText.ended(ended))
                .font(.footnote)
                .padding(6)
                .frame(maxWidth: .infinity)
                .background(.orange.opacity(0.2))
        } else if let error {
            Text(error)
                .font(.footnote)
                .padding(6)
                .frame(maxWidth: .infinity)
                .background(.red.opacity(0.15))
        }
    }

    @ViewBuilder private var accessBanner: some View {
        if model.state.ended == nil {
            if model.session.viewOnly {
                Text("Editors are view only.")
                    .font(.footnote)
                    .foregroundStyle(.secondary)
                    .padding(8)
                    .frame(maxWidth: .infinity)
                    .background(Color(uiColor: .secondarySystemBackground))
            } else if canTakeControl {
                HStack(spacing: 10) {
                    Image(systemName: "hand.raised.fill")
                        .foregroundStyle(.orange)
                    VStack(alignment: .leading, spacing: 1) {
                        Text("View only")
                            .font(.subheadline.weight(.semibold))
                        Text("Take control to type and use the keyboard.")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                    Spacer(minLength: 6)
                    Button("Take control") { takeControl() }
                        .buttonStyle(.borderedProminent)
                        .controlSize(.small)
                }
                .padding(.horizontal, 10)
                .padding(.vertical, 8)
                .background(Color.orange.opacity(0.12))
            } else {
                Text("View only. Turn on Full control for this iPhone on the computer.")
                    .font(.footnote)
                    .foregroundStyle(.secondary)
                    .padding(8)
                    .frame(maxWidth: .infinity)
                    .background(Color(uiColor: .secondarySystemBackground))
            }
        }
    }

    private var actionsMenu: some View {
        Menu {
            Button { askPaste() } label: { Label("Paste", systemImage: "doc.on.clipboard") }
                .disabled(!model.state.controls)
            Button {
                if let text = viewport.selectedText() {
                    handleLink(text)
                } else {
                    links.showToast("Select a link or path:line first.")
                }
            } label: { Label("Open Link from Selection", systemImage: "link") }
            Button {
                let text = viewport.readText()
                if text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                    error = "No terminal text to read."
                } else {
                    readText = text
                    showReadText = true
                }
            } label: {
                Label("Read as text", systemImage: "doc.text")
            }
            Divider()
            if model.reflow {
                Menu {
                    ForEach(TerminalTextScale.presets, id: \.self) { value in
                        Button {
                            setTextScale(value)
                        } label: {
                            Text(TerminalTextScale.label(value) + (value == textScale ? "  ✓" : ""))
                        }
                    }
                } label: {
                    Label("Text size (\(TerminalTextScale.label(textScale)))", systemImage: "textformat.size")
                }
                Text("Pinch in the terminal to change text size.")
            } else {
                Button { viewport.fitWidth() } label: { Label("Fit width", systemImage: "arrow.left.and.right") }
                Button { viewport.readable() } label: { Label("Readable size", systemImage: "textformat.size") }
                Divider()
                Button { fit() } label: { Label("Resize to phone", systemImage: "arrow.up.left.and.arrow.down.right") }
                    .disabled(!model.state.canResize)
                if model.state.controls && model.state.sizeOwner == "desktop" && model.state.ended == nil {
                    Text("A desktop window holds this terminal's size.")
                }
            }
        } label: {
            Image(systemName: "ellipsis.circle")
        }
        .accessibilityLabel("Terminal actions")
    }

    private func setTextScale(_ value: Double) {
        textScale = value
        TerminalTextScale.save(value)
    }

    /// Links and `path:line` from the terminal never reach the PTY.
    private func handleLink(_ text: String) {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.lowercased().hasPrefix("terminator-mark:") { return }
        if !links.openText(trimmed, project: model.session.project, room: host.id) {
            links.showToast("Not a link or path:line.")
        }
    }

    private func send(_ key: BarKey) {
        if key == .control {
            bar.ctrlLatched.toggle()
        } else if let bytes = key.bytes(applicationCursor: bar.applicationCursor) {
            model.type(bytes)
        }
    }

    private func askPaste() {
        guard model.state.controls, let text = UIPasteboard.general.string, PasteText.fits(text) else { return }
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

/// The visible terminal screen as native, selectable iOS text that follows
/// Dynamic Type and wraps to the phone width.
private struct TerminalTextSheet: View {
    let text: String
    @Environment(\.dismiss) private var dismiss
    @State private var copied = false

    var body: some View {
        NavigationStack {
            ScrollView {
                Text(text)
                    .font(.system(.body, design: .monospaced))
                    .textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding()
            }
            .navigationTitle("Terminal text")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarLeading) {
                    Button("Done") { dismiss() }
                }
                ToolbarItem(placement: .topBarTrailing) {
                    Button {
                        UIPasteboard.general.setItems(
                            [[UIPasteboard.typeAutomatic: text]],
                            options: [UIPasteboard.OptionsKey.localOnly: true]
                        )
                        copied = true
                    } label: {
                        Label(copied ? "Copied" : "Copy all", systemImage: copied ? "checkmark" : "doc.on.doc")
                    }
                }
            }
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
