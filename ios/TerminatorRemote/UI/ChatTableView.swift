import SwiftUI

/// A markdown table in a chat turn. Columns fit their text up to a limit,
/// then wrap; a table wider than the screen scrolls sideways.
struct ChatTableView: View {
    let table: MarkdownTable
    let project: String?
    let room: String?

    var body: some View {
        ScrollView(.horizontal, showsIndicators: true) {
            ChatTableGrid(table: table, project: project, room: room)
        }
        .scrollBounceBehavior(.basedOnSize, axes: .horizontal)
        .background(Theme.codeBackground, in: RoundedRectangle(cornerRadius: Theme.Radius.small, style: .continuous))
    }
}

/// The rows and columns of a `ChatTableView`.
struct ChatTableGrid: View {
    let table: MarkdownTable
    let project: String?
    let room: String?
    @ScaledMetric(relativeTo: .subheadline) private var columnLimit: CGFloat = 220

    var body: some View {
        Grid(alignment: .topLeading, horizontalSpacing: 16, verticalSpacing: 7) {
            GridRow {
                ForEach(Array(table.header.enumerated()), id: \.offset) { column, text in
                    cell(text, column: column)
                        .fontWeight(.semibold)
                        .accessibilityAddTraits(.isHeader)
                }
            }
            ForEach(Array(table.rows.enumerated()), id: \.offset) { _, row in
                Divider().gridCellUnsizedAxes(.horizontal)
                GridRow {
                    ForEach(Array(row.enumerated()), id: \.offset) { column, text in
                        cell(text, column: column)
                    }
                }
            }
        }
        .padding(10)
    }

    private func cell(_ text: String, column: Int) -> some View {
        let alignment = table.alignments[column]
        return WidthLimit(limit: columnLimit) {
            Text(ChatInline.attributed(text, project: project, room: room))
                .font(.subheadline)
                .foregroundStyle(Theme.textPrimary)
                .multilineTextAlignment(alignment.text)
        }
        .gridColumnAlignment(alignment.horizontal)
    }
}

/// Gives its one child its natural width up to `limit`, then wraps it.
/// `frame(maxWidth:)` does not wrap text inside a horizontal scroll view.
private struct WidthLimit: Layout {
    let limit: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        guard let child = subviews.first else { return .zero }
        let natural = child.sizeThatFits(.unspecified)
        guard natural.width > limit else { return natural }
        return child.sizeThatFits(ProposedViewSize(width: limit, height: nil))
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        subviews.first?.place(at: bounds.origin, proposal: ProposedViewSize(bounds.size))
    }
}

private extension MarkdownTable.Alignment {
    var horizontal: HorizontalAlignment {
        switch self {
        case .leading: return .leading
        case .center: return .center
        case .trailing: return .trailing
        }
    }

    var text: TextAlignment {
        switch self {
        case .leading: return .leading
        case .center: return .center
        case .trailing: return .trailing
        }
    }
}
