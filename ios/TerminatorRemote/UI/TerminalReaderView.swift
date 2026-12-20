import SwiftUI

/// Native reading view of the terminal screen and its scrollback (or of an
/// agent chat). The raw terminal stays mounted underneath and keeps building
/// state; this view shows the same content as selectable, searchable text in
/// the reader style chosen on this iPhone.
struct TerminalReaderView: View {
    let content: ReaderContent
    let project: String
    let room: String
    let ended: String?
    var markdown = false
    @Binding var style: ReaderStyle
    @ObservedObject var controller: ReaderController
    /// A tapped OSC 8 link: its target and visible text.
    var openTerminalLink: ((String, String) -> Void)?

    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private var colors: ReaderColors { ReaderColors.of(style.palette) }

    var body: some View {
        VStack(spacing: 0) {
            if let ended {
                InlineBanner(
                    text: TermErrorText.ended(ended),
                    icon: "flag.checkered",
                    tone: .neutral
                )
                .padding(.horizontal, Theme.Spacing.medium)
                .padding(.vertical, 6)
            }
            if content.isEmpty {
                EmptyStateView(
                    icon: "doc.plaintext",
                    title: "Nothing to read yet",
                    message: "Output appears here as text you can select and search."
                )
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                ReaderTextView(
                    text: content.text,
                    runs: content.runs,
                    markdown: markdown,
                    project: project,
                    room: room,
                    style: $style,
                    controller: controller,
                    openTerminalLink: openTerminalLink
                )
                .ignoresSafeArea(.container, edges: .bottom)
                .overlay(alignment: .bottomTrailing) { jumpButtons }
            }
        }
        .background(colors.swiftUIBackground)
    }

    @ViewBuilder private var jumpButtons: some View {
        if !controller.atBottom {
            Button {
                controller.scrollToBottom(animated: !reduceMotion)
                Announce.say("At newest output.")
            } label: {
                Label("Newest", systemImage: "arrow.down")
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(Color.white)
                    .padding(.horizontal, 14)
                    .frame(minHeight: Theme.tapTarget)
                    .background(Theme.accent, in: Capsule())
                    .shadow(color: .black.opacity(0.2), radius: 4, y: 2)
            }
            .buttonStyle(PressableButtonStyle())
            .padding(Theme.Spacing.medium)
            .accessibilityHint("Scrolls to the newest output.")
        }
    }
}

/// Text size, wrapping, font, theme and line spacing of the Reader. Changes
/// show at once behind the sheet and are saved on this iPhone.
struct ReaderStyleSheet: View {
    @Binding var style: ReaderStyle
    let kind: ReaderStyle.Kind
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    HStack(spacing: 12) {
                        stepButton("textformat.size.smaller", label: "Smaller text", delta: -1)
                        Slider(value: $style.fontSize, in: ReaderStyle.sizeRange, step: 1)
                            .accessibilityLabel("Text size")
                            .accessibilityValue("\(Int(style.fontSize)) points")
                        stepButton("textformat.size.larger", label: "Larger text", delta: 1)
                    }
                } header: {
                    Text("Text size · \(Int(style.fontSize)) pt")
                } footer: {
                    Text("You can also pinch the text.")
                }

                Section {
                    Toggle("Wrap long lines", isOn: $style.wrap)
                } footer: {
                    Text(style.wrap
                        ? "Long lines continue on the next row."
                        : "Tables and boxes keep their shape. Scroll sideways for long lines.")
                }

                Section("Font") {
                    Picker("Font", selection: $style.face) {
                        ForEach(ReaderStyle.Face.allCases) { Text($0.title).tag($0) }
                    }
                    .pickerStyle(.segmented)
                    .labelsHidden()
                }

                Section("Theme") {
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 10) {
                            ForEach(ReaderStyle.Palette.allCases) { palette in
                                paletteButton(palette)
                            }
                        }
                        .padding(.vertical, 4)
                    }
                }

                Section {
                    Slider(value: $style.lineSpacing, in: ReaderStyle.spacingRange, step: 1)
                        .accessibilityLabel("Line spacing")
                        .accessibilityValue("\(Int(style.lineSpacing)) points")
                } header: {
                    Text("Line spacing · \(Int(style.lineSpacing)) pt")
                }

                Section {
                    Button("Reset to Default") {
                        style = ReaderStyle.defaults(kind)
                        Announce.say("Reader display reset.")
                    }
                    .disabled(style == ReaderStyle.defaults(kind))
                }
            }
            .navigationTitle("Reader Display")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                }
            }
        }
        .presentationDetents([.medium, .large])
        .presentationBackgroundInteraction(.enabled(upThrough: .medium))
    }

    private func stepButton(_ icon: String, label: String, delta: Double) -> some View {
        Button {
            style.fontSize = ReaderStyle.clampSize(style.fontSize + delta)
        } label: {
            Image(systemName: icon)
                .frame(minWidth: Theme.tapTarget, minHeight: Theme.tapTarget)
        }
        .buttonStyle(.borderless)
        .accessibilityLabel(label)
    }

    private func paletteButton(_ palette: ReaderStyle.Palette) -> some View {
        let colors = ReaderColors.of(palette)
        let selected = style.palette == palette
        return Button {
            style.palette = palette
        } label: {
            VStack(spacing: 6) {
                Text("Aa")
                    .font(.system(.headline, design: style.face == .mono ? .monospaced : .default))
                    .foregroundStyle(Color(uiColor: colors.text))
                    .frame(width: 56, height: 44)
                    .background(Color(uiColor: colors.background), in: RoundedRectangle(cornerRadius: Theme.Radius.small))
                    .overlay(
                        RoundedRectangle(cornerRadius: Theme.Radius.small)
                            .strokeBorder(selected ? Theme.accent : Theme.cardBorder, lineWidth: selected ? 2.5 : 1)
                    )
                Text(palette.title)
                    .font(.caption)
                    .foregroundStyle(selected ? Theme.accent : Theme.textSecondary)
            }
        }
        .buttonStyle(.plain)
        .accessibilityLabel("\(palette.title) theme")
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}
