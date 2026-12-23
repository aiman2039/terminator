import SwiftUI

/// Every field of a permission prompt with its exact text: plain monospaced
/// text, no Markdown, links, selection or "…". All rows are laid out at once
/// (not lazily), so the end mark is on the screen only after the whole text.
struct PermissionDetailsView: View {
    static let space = "permission-details"

    let details: PromptDetails
    /// The height of the visible part of the scroll view.
    let viewport: CGFloat
    let endShown: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: Theme.Spacing.medium) {
            field("Tool", details.tool)
            ForEach(Array(details.fields.enumerated()), id: \.offset) { _, item in
                field(item.name, item.value)
            }
            Label("End of the request", systemImage: "checkmark.circle")
                .font(.footnote.weight(.semibold))
                .foregroundStyle(Theme.textSecondary)
                .fixedSize(horizontal: false, vertical: true)
                .background { endMark }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    /// Reports when its lower edge is in the visible part (a short text needs
    /// no scroll). VoiceOver scrolls it there when it reads the end mark.
    private var endMark: some View {
        GeometryReader { proxy in
            let bottom = proxy.frame(in: .named(Self.space)).maxY
            Color.clear
                .onChange(of: viewport > 0 && bottom <= viewport + 1, initial: true) { _, visible in
                    if visible { endShown() }
                }
        }
        .accessibilityHidden(true)
    }

    private func field(_ name: String, _ value: String) -> some View {
        let rows = PromptRow.rows(value)
        let numbered = rows.last { $0.line != nil }?.line ?? 1 > 1
        return VStack(alignment: .leading, spacing: 4) {
            Text(verbatim: name)
                .font(.themeMono(.caption))
                .foregroundStyle(Theme.textSecondary)
                .fixedSize(horizontal: false, vertical: true)
                .accessibilityAddTraits(.isHeader)
            VStack(alignment: .leading, spacing: 0) {
                if value.isEmpty {
                    Text("Empty")
                        .font(.callout.italic())
                        .foregroundStyle(Theme.textSecondary)
                } else {
                    ForEach(Array(rows.enumerated()), id: \.offset) { _, row in
                        PromptRowView(row: row, numbered: numbered)
                    }
                }
            }
            .padding(10)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Theme.codeBackground, in: RoundedRectangle(cornerRadius: Theme.Radius.small))
        }
        .environment(\.layoutDirection, .leftToRight)
    }
}

private struct PromptRowView: View {
    let row: PromptRow
    let numbered: Bool

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            if numbered {
                Text(verbatim: row.line.map(String.init) ?? "")
                    .font(.system(size: 11, design: .monospaced))
                    .foregroundStyle(Theme.textTertiary)
                    .frame(minWidth: 22, alignment: .trailing)
            }
            // An empty text has no height: a blank line must stay visible.
            Text(verbatim: row.text.isEmpty ? " " : row.text)
                .font(.themeMono(.callout))
                .foregroundStyle(Theme.textPrimary)
                .multilineTextAlignment(.leading)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(verbatim: spoken))
        .speechAlwaysIncludesPunctuation()
    }

    private var spoken: String {
        let blank = row.text.allSatisfy(\.isWhitespace)
        let text = row.text.isEmpty ? "blank" : blank ? "only spaces" : row.text
        guard numbered, let line = row.line else { return text }
        return "Line \(line): \(text)"
    }
}
