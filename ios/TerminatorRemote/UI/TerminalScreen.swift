import SwiftUI
import UIKit

/// A live terminal. View mode is read only (pan, pinch, fit width). Full
/// control adds the keyboard, the key bar, Paste and Resize to phone.
struct TerminalScreen: View {
    @ObservedObject var model: TerminalModel
    @ObservedObject var host: HostClient
    let session: SessionInfo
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
            PermissionBanner(host: host, sessionId: session.id)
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
        .background(Theme.terminalBackground)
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
            InlineBanner(
                text: TermErrorText.ended(ended),
                icon: "flag.checkered",
                tone: .warning
            )
            .padding(.horizontal, 8)
            .padding(.vertical, 4)
        } else if let error {
            InlineBanner(
                text: error,
                icon: "exclamationmark.triangle.fill",
                tone: .danger,
                dismiss: { self.error = nil }
            )
            .padding(.horizontal, 8)
            .padding(.vertical, 4)
        }
    }

    @ViewBuilder private var accessBanner: some View {
        if model.state.ended == nil {
            if model.session.viewOnly {
                InlineBanner(text: "Editors are view only.", icon: "eye", tone: .neutral)
                    .padding(.horizontal, 8)
                    .padding(.vertical, 4)
            } else if canTakeControl {
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: 10) {
                        takeControlText
                        Spacer(minLength: 6)
                        takeControlButton
                    }
                    VStack(alignment: .leading, spacing: 8) {
                        takeControlText
                        takeControlButton
                    }
                }
                .padding(.horizontal, 10)
                .padding(.vertical, 8)
                .background(Theme.warningBackground)
            } else {
                InlineBanner(
                    text: "View only. Turn on Full control for this iPhone on the computer.",
                    icon: "eye",
                    tone: .neutral
                )
                .padding(.horizontal, 8)
                .padding(.vertical, 4)
            }
        }
    }

    private var takeControlText: some View {
        HStack(spacing: 10) {
            Image(systemName: "hand.raised.fill")
                .foregroundStyle(Theme.warning)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 1) {
                Text("View only")
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(Theme.textPrimary)
                Text("Take control to type and use the keyboard.")
                    .font(.caption)
                    .foregroundStyle(Theme.textSecondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
    }

    private var takeControlButton: some View {
        Button("Take control") { takeControl() }
            .buttonStyle(PrimaryButtonStyle())
            .accessibilityHint("Asks for Face ID. The other iPhone becomes view only.")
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
            if model.session.viewOnly {
                Divider()
                Text("Editors are view only.")
            }
        } label: {
            Image(systemName: "ellipsis.circle")
                .frame(minWidth: Theme.tapTarget, minHeight: Theme.tapTarget)
        }
        .accessibilityLabel("Terminal actions")
    }

    private func setTextScale(_ value: Double) {
        textScale = value
        TerminalTextScale.save(value)
        Announce.say("Text size \(TerminalTextScale.label(value)).")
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
            Announce.say(bar.ctrlLatched
                ? "Control on. The next typed key is sent with Control."
                : "Control off.")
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
            .background(Theme.groupedBackground)
            .navigationTitle("Terminal text")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarLeading) {
                    Button("Done") { dismiss() }
                        .frame(minHeight: Theme.tapTarget)
                }
                ToolbarItem(placement: .topBarTrailing) {
                    Button {
                        UIPasteboard.general.setItems(
                            [[UIPasteboard.typeAutomatic: text]],
                            options: [UIPasteboard.OptionsKey.localOnly: true]
                        )
                        copied = true
                        Announce.say("Terminal text copied.")
                    } label: {
                        Label(copied ? "Copied" : "Copy all", systemImage: copied ? "checkmark" : "doc.on.doc")
                    }
                    .accessibilityHint("Copies the terminal text.")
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
                        .tint(key == .control && bar.ctrlLatched ? Theme.accent : Theme.textSecondary)
                        .font(.themeMono(.callout))
                        .frame(minWidth: Theme.tapTarget, minHeight: Theme.tapTarget)
                        .accessibilityLabel(key.accessibilityLabel)
                        .accessibilityValue(key == .control ? (bar.ctrlLatched ? "On" : "Off") : "")
                        .accessibilityHint(key.accessibilityHint)
                        .accessibilityAddTraits(key == .control && bar.ctrlLatched ? .isSelected : [])
                }
            }
            .padding(.horizontal, 8)
            .padding(.vertical, 4)
        }
        .background(Theme.terminalSurface)
    }
}
