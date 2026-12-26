import SwiftUI

/// A markdown table in a chat turn. The columns share the width of the chat
/// and wrap; only a table whose columns would get too narrow scrolls sideways.
struct ChatTableView: View {
    let table: MarkdownTable
    let project: String?
    let room: String?

    var body: some View {
        ViewThatFits(in: .horizontal) {
            ChatTableGrid(table: table, project: project, room: room, scrolls: false)
            ScrollView(.horizontal, showsIndicators: true) {
                ChatTableGrid(table: table, project: project, room: room, scrolls: true)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Theme.codeBackground, in: RoundedRectangle(cornerRadius: Theme.Radius.small, style: .continuous))
    }
}

/// The rows and columns of a `ChatTableView`.
struct ChatTableGrid: View {
    let table: MarkdownTable
    let project: String?
    let room: String?
    let scrolls: Bool
    @ScaledMetric(relativeTo: .subheadline) private var columnMinimum: CGFloat = 84
    @ScaledMetric(relativeTo: .subheadline) private var columnLimit: CGFloat = 220

    var body: some View {
        TableLayout(columns: table.header.count, minimum: columnMinimum, limit: scrolls ? columnLimit : nil) {
            ForEach(Array(table.header.enumerated()), id: \.offset) { column, text in
                cell(text, column: column)
                    .fontWeight(.semibold)
                    .accessibilityAddTraits(.isHeader)
            }
            ForEach(Array(table.rows.enumerated()), id: \.offset) { _, row in
                Divider()
                ForEach(Array(row.enumerated()), id: \.offset) { column, text in
                    cell(text, column: column)
                }
            }
        }
        .padding(10)
    }

    private func cell(_ text: String, column: Int) -> some View {
        let alignment = table.alignments[column]
        return Text(ChatInline.attributed(text, project: project, room: room))
            .font(.subheadline)
            .foregroundStyle(Theme.textPrimary)
            .multilineTextAlignment(alignment.text)
            .fixedSize(horizontal: false, vertical: true)
            .frame(maxWidth: .infinity, alignment: Alignment(horizontal: alignment.horizontal, vertical: .top))
    }
}

/// Places the header cells, then a divider and the cells of each row.
/// With a `limit` (in a scroll view) each column has its natural width up to
/// it. Without one the columns share the proposed width, and the ideal width
/// is the least one that stays readable, which `ViewThatFits` tests.
private struct TableLayout: Layout {
    let columns: Int
    let minimum: CGFloat
    let limit: CGFloat?
    private let gap: CGFloat = 16
    private let rowGap: CGFloat = 7

    struct Cache {
        var natural: [Double]
        /// The last measured width with its column widths and row heights.
        var measured: (width: CGFloat?, columns: [Double], rows: [CGFloat])?
    }

    func makeCache(subviews: Subviews) -> Cache {
        var natural = [Double](repeating: 0, count: columns)
        for (index, view) in subviews.enumerated() {
            guard let column = column(index) else { continue }
            natural[column] = max(natural[column], Double(view.sizeThatFits(.unspecified).width.rounded(.up)))
        }
        return Cache(natural: natural)
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout Cache) -> CGSize {
        let (widths, rows) = measure(proposal.width, subviews, &cache)
        let height = rows.reduce(0, +) + CGFloat(max(0, rows.count - 1)) * (2 * rowGap + 1)
        return CGSize(width: CGFloat(widths.reduce(0, +)) + gaps, height: height)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout Cache) {
        let (widths, rows) = measure(proposal.width, subviews, &cache)
        var y = bounds.minY
        var x = bounds.minX
        var row = 0
        for (index, view) in subviews.enumerated() {
            guard let column = column(index) else {
                y += rows[row] + rowGap
                view.place(at: CGPoint(x: bounds.minX, y: y), proposal: ProposedViewSize(width: bounds.width, height: 1))
                y += 1 + rowGap
                x = bounds.minX
                row += 1
                continue
            }
            let width = CGFloat(widths[column])
            view.place(at: CGPoint(x: x, y: y), proposal: ProposedViewSize(width: width, height: rows[row]))
            x += width + gap
        }
    }

    private var gaps: CGFloat { CGFloat(max(0, columns - 1)) * gap }

    /// The column of a cell; nil for a divider.
    private func column(_ index: Int) -> Int? {
        guard index >= columns else { return index }
        let place = (index - columns) % (columns + 1)
        return place == 0 ? nil : place - 1
    }

    private func measure(_ width: CGFloat?, _ subviews: Subviews, _ cache: inout Cache) -> ([Double], [CGFloat]) {
        if let last = cache.measured, last.width == width { return (last.columns, last.rows) }
        let widths: [Double]
        if let limit {
            widths = cache.natural.map { min($0, Double(limit)) }
        } else {
            let available = width.map { Double($0 - gaps) } ?? 0
            widths = TableColumns.widths(natural: cache.natural, minimum: Double(minimum), available: available)
        }
        var rows: [CGFloat] = [0]
        for (index, view) in subviews.enumerated() {
            guard let column = column(index) else {
                rows.append(0)
                continue
            }
            let size = view.sizeThatFits(ProposedViewSize(width: CGFloat(widths[column]), height: nil))
            rows[rows.count - 1] = max(rows[rows.count - 1], size.height)
        }
        cache.measured = (width, widths, rows)
        return (widths, rows)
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
