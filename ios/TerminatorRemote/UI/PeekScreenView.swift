import SwiftUI
import UIKit

/// The text of a Peek. It starts fitted to the width of the iPhone; a pinch
/// or the text size menu makes it larger, and then it scrolls both ways.
struct PeekScreenView: View {
    let screen: String
    /// The chosen text size; 0 fits the width.
    @Binding var size: Double
    /// The size when the pinch started.
    @State private var pinchStart: Double?

    private static let padding = 8.0
    private static let measured = 10.0

    var body: some View {
        let text = PeekScreen.trimmed(screen)
        let width = Self.width(of: text)
        GeometryReader { area in
            let fit = PeekScreen.fit(
                width: width,
                at: Self.measured,
                available: area.size.width - 2 * Self.padding
            )
            let shown = size > 0 ? PeekScreen.clamp(size) : fit
            ScrollView([.vertical, .horizontal]) {
                Text(text)
                    .font(.system(size: shown, design: .monospaced))
                    .foregroundStyle(Theme.textPrimary)
                    .textSelection(.enabled)
                    .fixedSize()
                    .padding(Self.padding)
                    .frame(minWidth: area.size.width, minHeight: area.size.height, alignment: .topLeading)
            }
            .background(Theme.codeBackground)
            .simultaneousGesture(
                MagnifyGesture()
                    .onChanged { value in
                        let start = pinchStart ?? shown
                        pinchStart = start
                        let next = start * value.magnification
                        // At the fitted size or below, follow the width again.
                        size = next <= fit ? 0 : PeekScreen.clamp(next)
                    }
                    .onEnded { _ in pinchStart = nil }
            )
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    sizeMenu(shown: shown, fit: fit)
                }
            }
        }
    }

    private func sizeMenu(shown: Double, fit: Double) -> some View {
        Menu {
            Button {
                size = PeekScreen.clamp(shown * PeekScreen.step)
            } label: {
                Label("Larger", systemImage: "plus.magnifyingglass")
            }
            .disabled(shown >= PeekScreen.sizeRange.upperBound)
            Button {
                let next = shown / PeekScreen.step
                size = next <= fit ? 0 : next
            } label: {
                Label("Smaller", systemImage: "minus.magnifyingglass")
            }
            .disabled(shown <= fit)
            Button {
                size = 0
            } label: {
                Label("Fit width", systemImage: "arrow.left.and.right")
            }
            .disabled(size == 0)
        } label: {
            Image(systemName: "textformat.size")
        }
        .accessibilityLabel("Text size")
    }

    /// The width of the widest line at `measured` points.
    private static func width(of text: String) -> Double {
        let font = UIFont.monospacedSystemFont(ofSize: measured, weight: .regular)
        return Double((text as NSString).size(withAttributes: [.font: font]).width)
    }
}
