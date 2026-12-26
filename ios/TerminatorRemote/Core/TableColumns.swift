import Foundation

/// Column widths of a chat table.
enum TableColumns {
    /// Shares `available` between the columns: each keeps its natural width
    /// when all fit. Otherwise a column gets at least its natural width or
    /// `minimum`, and columns with more text get more of the rest.
    static func widths(natural: [Double], minimum: Double, available: Double) -> [Double] {
        guard natural.reduce(0, +) > available else { return natural }
        var widths = natural.map { min($0, minimum) }
        var rest = available - widths.reduce(0, +)
        var open = natural.indices.filter { widths[$0] < natural[$0] }
        while rest > 0.5, !open.isEmpty {
            // The square root keeps one long column from starving the others.
            let weights = open.map { (natural[$0] - widths[$0]).squareRoot() }
            let total = weights.reduce(0, +)
            guard total > 0 else { break }
            let share = rest
            for (column, weight) in zip(open, weights) {
                let added = min(share * weight / total, natural[column] - widths[column])
                widths[column] += added
                rest -= added
            }
            open = open.filter { natural[$0] - widths[$0] > 0.5 }
        }
        return widths
    }
}
