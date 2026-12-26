import SwiftUI

/// Assistant markdown in a chat bubble: headings, lists, quotes, rules, tables
/// and fenced code (monospaced, on a subtle background, diff lines tinted).
/// Inline bold, italic, code and visible links come from `LinkText`.
struct ChatProseView: View {
    let text: String
    let project: String?
    let room: String?
    /// True for the text of a quote: a quote in it stays text, so deep
    /// nesting cannot build an endless view.
    var quoted = false

    var body: some View {
        let blocks = MarkdownBlocks.parse(text)
        VStack(alignment: .leading, spacing: 8) {
            ForEach(Array(blocks.enumerated()), id: \.offset) { _, block in
                blockView(block)
            }
        }
    }

    @ViewBuilder private func blockView(_ block: MarkdownBlock) -> some View {
        switch block {
        case let .heading(level, text):
            inline(text)
                .font(headingFont(level))
                .padding(.top, level <= 2 ? 4 : 2)
                .accessibilityAddTraits(.isHeader)
        case let .paragraph(text):
            inline(text).font(.body)
        case let .listItem(marker, depth, text):
            HStack(alignment: .firstTextBaseline, spacing: 6) {
                Text(marker)
                    .font(marker == "•" ? .body : .body.monospacedDigit())
                    .foregroundStyle(Theme.textSecondary)
                    .accessibilityHidden(marker == "•")
                inline(text).font(.body)
            }
            .padding(.leading, CGFloat(depth) * 16)
        case let .quote(text):
            HStack(alignment: .top, spacing: 8) {
                RoundedRectangle(cornerRadius: 1.5)
                    .fill(Theme.accent.opacity(0.55))
                    .frame(width: 3)
                if !quoted, MarkdownBlocks.hasTable(text) {
                    ChatProseView(text: text, project: project, room: room, quoted: true)
                } else {
                    inline(text)
                        .font(.body)
                        .foregroundStyle(Theme.textSecondary)
                }
            }
            .fixedSize(horizontal: false, vertical: true)
        case let .code(language, lines):
            ChatCodeBlock(language: language, lines: lines)
        case let .table(table):
            ChatTableView(table: table, project: project, room: room)
        case .rule:
            Divider().padding(.vertical, 2)
        }
    }

    private func inline(_ text: String) -> some View {
        Text(ChatInline.attributed(text, project: project, room: room))
            .foregroundStyle(Theme.textPrimary)
            .fixedSize(horizontal: false, vertical: true)
            .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func headingFont(_ level: Int) -> Font {
        switch level {
        case 1: return .title3.weight(.bold)
        case 2: return .headline.weight(.bold)
        default: return .subheadline.weight(.semibold)
        }
    }
}

/// Inline markdown with tappable visible links; code spans get a subtle
/// background.
enum ChatInline {
    static func attributed(_ text: String, project: String?, room: String?) -> AttributedString {
        var out = LinkText.attributed(text, project: project, room: room)
        let code = out.runs.compactMap { run in
            run.inlinePresentationIntent?.contains(.code) == true ? run.range : nil
        }
        for range in code {
            out[range].backgroundColor = Theme.codeBackground
        }
        return out
    }
}

/// A fenced code block. Diff-like blocks tint added, removed and hunk lines.
struct ChatCodeBlock: View {
    let language: String
    let lines: [String]

    var body: some View {
        let diff = MarkdownBlocks.isDiff(language: language, lines: lines)
        VStack(alignment: .leading, spacing: 0) {
            if !language.isEmpty {
                Text(language)
                    .font(.caption2.weight(.semibold))
                    .foregroundStyle(Theme.textSecondary)
                    .padding(.horizontal, 10)
                    .padding(.top, 6)
            }
            ScrollView(.horizontal, showsIndicators: false) {
                if diff {
                    VStack(alignment: .leading, spacing: 0) {
                        ForEach(Array(lines.enumerated()), id: \.offset) { _, line in
                            diffLine(line)
                        }
                    }
                    .padding(.vertical, 8)
                } else {
                    Text(lines.joined(separator: "\n"))
                        .font(.themeMono(.caption))
                        .foregroundStyle(Theme.textPrimary)
                        .padding(10)
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Theme.codeBackground, in: RoundedRectangle(cornerRadius: Theme.Radius.small, style: .continuous))
    }

    private func diffLine(_ line: String) -> some View {
        let kind = MarkdownBlocks.diffKind(line)
        return Text(line.isEmpty ? " " : line)
            .font(.themeMono(.caption, weight: kind == .header ? .semibold : .regular))
            .foregroundStyle(foreground(kind))
            .padding(.horizontal, 10)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(background(kind))
    }

    private func foreground(_ kind: MarkdownDiffKind?) -> Color {
        switch kind {
        case .added: return Theme.diffAddedText
        case .removed: return Theme.diffRemovedText
        case .hunk: return Theme.accent
        case .header, nil: return Theme.textPrimary
        }
    }

    private func background(_ kind: MarkdownDiffKind?) -> Color {
        switch kind {
        case .added: return Theme.diffAddedBackground
        case .removed: return Theme.diffRemovedBackground
        case .hunk: return Theme.diffHunkBackground
        case .header, nil: return .clear
        }
    }
}
