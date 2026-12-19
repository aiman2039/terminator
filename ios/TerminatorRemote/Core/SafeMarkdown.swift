import Foundation

/// Markdown for chat bubbles with all link activation stripped. A message
/// can show `[trusted](https://evil.example)`: SwiftUI would open the hidden
/// target. Removing the link attribute keeps the visible text only; no
/// scheme (including terminator://) is ever opened from a chat bubble.
enum SafeMarkdown {
    static func render(_ text: String) -> AttributedString {
        let options = AttributedString.MarkdownParsingOptions(interpretedSyntax: .inlineOnlyPreservingWhitespace)
        var attributed = (try? AttributedString(markdown: text, options: options)) ?? AttributedString(text)
        let linkRanges = attributed.runs.compactMap { run in
            run.link == nil ? nil : run.range
        }
        for range in linkRanges {
            attributed[range].link = nil
        }
        return attributed
    }

    static func hasLinks(_ attributed: AttributedString) -> Bool {
        attributed.runs.contains { $0.link != nil }
    }
}
