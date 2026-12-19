import SwiftUI

/// Native reading view of the terminal screen and its scrollback. The raw
/// terminal stays mounted underneath and keeps building state; this view
/// renders the same content as wrapped, selectable text in the app theme.
struct TerminalReaderView: View {
    let text: String
    let project: String
    let room: String
    let ended: String?

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var atBottom = true

    var body: some View {
        GeometryReader { outer in
            ScrollViewReader { proxy in
                ZStack(alignment: .bottomTrailing) {
                    ScrollView {
                        VStack(alignment: .leading, spacing: 12) {
                            if text.isEmpty {
                                EmptyStateView(
                                    icon: "doc.plaintext",
                                    title: "Nothing to read yet",
                                    message: "Terminal output appears here as readable text."
                                )
                            } else {
                                Text(LinkText.attributed(text, project: project, room: room))
                                    .font(.system(.body, design: .monospaced))
                                    .lineSpacing(4)
                                    .foregroundStyle(Theme.textPrimary)
                                    .textSelection(.enabled)
                                    .frame(maxWidth: .infinity, alignment: .leading)
                                    .padding(Theme.Spacing.large)
                                    .background(
                                        Theme.surface,
                                        in: RoundedRectangle(cornerRadius: Theme.Radius.card, style: .continuous)
                                    )
                                    .overlay(
                                        RoundedRectangle(cornerRadius: Theme.Radius.card, style: .continuous)
                                            .strokeBorder(Theme.cardBorder, lineWidth: 1)
                                    )
                            }
                            if let ended {
                                InlineBanner(
                                    text: TermErrorText.ended(ended),
                                    icon: "flag.checkered",
                                    tone: .neutral
                                )
                            }
                            Color.clear
                                .frame(height: 1)
                                .id("reader-bottom")
                                .background(
                                    GeometryReader { marker in
                                        Color.clear.preference(
                                            key: ReaderBottomKey.self,
                                            value: marker.frame(in: .named("reader-scroll")).maxY
                                        )
                                    }
                                )
                        }
                        .padding(Theme.Spacing.medium)
                    }
                    .coordinateSpace(name: "reader-scroll")
                    .onPreferenceChange(ReaderBottomKey.self) { maxY in
                        atBottom = maxY <= outer.size.height + 48
                    }
                    .onAppear { scrollToBottom(proxy) }
                    .onChange(of: text) { _, _ in
                        if atBottom { scrollToBottom(proxy) }
                    }
                    if !atBottom && !text.isEmpty {
                        Button {
                            atBottom = true
                            scrollToBottom(proxy, animated: !reduceMotion)
                            Announce.say("At newest output.")
                        } label: {
                            Label("Jump to newest", systemImage: "arrow.down.circle.fill")
                                .font(.subheadline.weight(.semibold))
                                .foregroundStyle(Color.white)
                                .padding(.horizontal, 14)
                                .padding(.vertical, 10)
                                .frame(minHeight: Theme.tapTarget)
                                .background(Theme.accent, in: Capsule())
                                .shadow(radius: 4, y: 2)
                        }
                        .buttonStyle(PressableButtonStyle())
                        .padding(Theme.Spacing.medium)
                        .accessibilityHint("Scrolls to the newest terminal output.")
                    }
                }
            }
        }
        .background(Theme.groupedBackground)
    }

    private func scrollToBottom(_ proxy: ScrollViewProxy, animated: Bool = false) {
        DispatchQueue.main.async {
            if animated && !reduceMotion {
                withAnimation(.default) {
                    proxy.scrollTo("reader-bottom", anchor: .bottom)
                }
            } else {
                proxy.scrollTo("reader-bottom", anchor: .bottom)
            }
        }
    }
}

private struct ReaderBottomKey: PreferenceKey {
    static var defaultValue: CGFloat = 0
    static func reduce(value: inout CGFloat, nextValue: () -> CGFloat) {
        value = nextValue()
    }
}
