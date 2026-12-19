import SwiftUI
import UIKit

/// A live terminal. View mode is read only (pan, pinch, fit width). Full
/// control adds the keyboard, the key bar, Paste and Resize to phone.
/// Reader is a clean native text view of the screen and its scrollback.
struct TerminalScreen: View {
    @ObservedObject var model: TerminalModel
    @ObservedObject var host: HostClient
    let session: SessionInfo
    let canTakeControl: Bool
    let takeControl: () -> Void
    @Binding var reader: Bool
    @EnvironmentObject private var links: LinkCoordinator
    @StateObject private var bar = KeyBarState()
    @StateObject private var viewport = TerminalViewport()
    @State private var pasteText: String?
    @State private var error: String?
    @State private var phoneSize: (rows: Int, cols: Int)?
    @State private var textScale = TerminalTextScale.load()
    @State private var readerText = ""

    var body: some View {
        VStack(spacing: 0) {
            banner
            PermissionBanner(host: host, sessionId: session.id)
            if !model.state.controls {
                accessBanner
            }
            viewPicker
            ZStack {
                TerminalHost(
                    model: model,
                    bar: bar,
                    viewport: viewport,
                    phoneSize: $phoneSize,
                    textScale: textScale,
                    readerActive: reader,
                    onScaleChange: setTextScale,
                    onReaderText: { readerText = $0 },
                    openLink: handleLink
                )
                .id(model.id)
                .opacity(reader ? 0 : 1)
                .allowsHitTesting(!reader)
                .accessibilityHidden(reader)
                if reader {
                    TerminalReaderView(
                        text: readerText,
                        project: model.session.project,
                        room: host.id,
                        ended: model.state.ended
                    )
                    .environment(\.openURL, links.openURLAction(project: model.session.project, room: host.id))
                }
            }
            .overlay(alignment: .bottomTrailing) {
                if !reader {
                    TerminalScrollControls(
                        scrollUp: { viewport.scrollUp() },
                        scrollDown: { viewport.scrollDown() }
                    )
                    .padding(.trailing, 8)
                    .padding(.bottom, 12)
                }
            }
            if model.state.controls && !reader {
                KeyBar(
                    bar: bar,
                    press: { key in send(key) },
                    scrollUp: { viewport.scrollUp() },
                    scrollDown: { viewport.scrollDown() }
                )
            }
        }
        .background(reader ? Theme.groupedBackground : Theme.terminalBackground)
        .toolbar {
            ToolbarItemGroup(placement: .topBarTrailing) {
                actionsMenu
            }
        }
        .onAppear { model.setVisible(true) }
        .onDisappear { model.setVisible(false) }
        .onChange(of: reader) { _, on in
            if on {
                viewport.dismissKeyboard()
                let text = viewport.readText()
                if !text.isEmpty { readerText = text }
                Announce.say("Reader view on.")
            } else {
                Announce.say("Terminal view on.")
            }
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

    private var viewPicker: some View {
        Picker("Terminal view", selection: $reader) {
            Text("Terminal").tag(false)
            Text("Reader").tag(true)
        }
        .pickerStyle(.segmented)
        .padding(.horizontal, 12)
        .padding(.vertical, 6)
        .background(reader ? Theme.groupedBackground : Theme.terminalSurface)
        .accessibilityLabel("Terminal view")
        .accessibilityHint("Terminal shows the live terminal. Reader shows the same text wrapped for reading.")
    }

    private var actionsMenu: some View {
        Menu {
            if reader {
                Button { copyReaderText() } label: { Label("Copy all text", systemImage: "doc.on.doc") }
                Text("Select text in the reader to copy part of it.")
            } else {
                Button { reader = true } label: {
                    Label("Reader view", systemImage: "doc.plaintext")
                }
                Divider()
                Button { askPaste() } label: { Label("Paste", systemImage: "doc.on.clipboard") }
                    .disabled(!model.state.controls)
                Button {
                    if let text = viewport.selectedText() {
                        handleLink(text)
                    } else {
                        links.showToast("Select a link or path:line first.")
                    }
                } label: { Label("Open Link from Selection", systemImage: "link") }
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
            }
        } label: {
            Image(systemName: "ellipsis.circle")
                .frame(minWidth: Theme.tapTarget, minHeight: Theme.tapTarget)
        }
        .accessibilityLabel("Terminal actions")
    }

    private func copyReaderText() {
        let text = readerText.isEmpty ? viewport.readText() : readerText
        guard !text.isEmpty else {
            links.showToast("No terminal text to copy.")
            return
        }
        UIPasteboard.general.setItems(
            [[UIPasteboard.typeAutomatic: text]],
            options: [UIPasteboard.OptionsKey.localOnly: true]
        )
        Announce.say("Terminal text copied.")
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

/// A small floating up/down control so the user can page through terminal
/// history without a two-finger gesture. In Full control an alternate-screen
/// app gets Page Up/Down; a normal buffer scrolls its own scrollback.
struct TerminalScrollControls: View {
    let scrollUp: () -> Void
    let scrollDown: () -> Void

    var body: some View {
        VStack(spacing: 0) {
            Button(action: scrollUp) {
                Image(systemName: "chevron.up")
                    .font(.body.weight(.semibold))
                    .foregroundStyle(Theme.terminalForeground)
                    .frame(width: Theme.tapTarget, height: Theme.tapTarget)
                    .contentShape(Rectangle())
            }
            .buttonStyle(PressableButtonStyle())
            .accessibilityLabel("Scroll up")
            .accessibilityHint("Shows older terminal history.")
            Rectangle()
                .fill(Color.white.opacity(0.18))
                .frame(width: 24, height: 1)
            Button(action: scrollDown) {
                Image(systemName: "chevron.down")
                    .font(.body.weight(.semibold))
                    .foregroundStyle(Theme.terminalForeground)
                    .frame(width: Theme.tapTarget, height: Theme.tapTarget)
                    .contentShape(Rectangle())
            }
            .buttonStyle(PressableButtonStyle())
            .accessibilityLabel("Scroll down")
            .accessibilityHint("Shows newer terminal output.")
        }
        .background(Theme.terminalSurface.opacity(0.92), in: Capsule())
        .overlay(
            Capsule().strokeBorder(Color.white.opacity(0.16), lineWidth: 1)
        )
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

/// Esc, Tab, Ctrl, arrows, Ctrl-C and a few symbols, above the keyboard,
/// with fixed scroll up/down buttons at the trailing edge.
struct KeyBar: View {
    @ObservedObject var bar: KeyBarState
    let press: (BarKey) -> Void
    let scrollUp: () -> Void
    let scrollDown: () -> Void

    var body: some View {
        HStack(spacing: 0) {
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
            Rectangle()
                .fill(Color.white.opacity(0.16))
                .frame(width: 1)
                .padding(.vertical, 8)
            Button(action: scrollUp) {
                Image(systemName: "chevron.up")
                    .font(.callout.weight(.semibold))
                    .foregroundStyle(Theme.terminalForeground)
                    .frame(width: Theme.tapTarget, height: Theme.tapTarget)
                    .contentShape(Rectangle())
            }
            .buttonStyle(PressableButtonStyle())
            .accessibilityLabel("Scroll up")
            .accessibilityHint("Shows older terminal history.")
            Button(action: scrollDown) {
                Image(systemName: "chevron.down")
                    .font(.callout.weight(.semibold))
                    .foregroundStyle(Theme.terminalForeground)
                    .frame(width: Theme.tapTarget, height: Theme.tapTarget)
                    .contentShape(Rectangle())
            }
            .buttonStyle(PressableButtonStyle())
            .accessibilityLabel("Scroll down")
            .accessibilityHint("Shows newer terminal output.")
        }
        .background(Theme.terminalSurface)
    }
}
