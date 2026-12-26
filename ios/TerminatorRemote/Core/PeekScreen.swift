import Foundation

/// How Peek shows a computer screen on the narrow iPhone screen.
enum PeekScreen {
    /// Text size in points. The low end fits about 120 columns.
    static let sizeRange: ClosedRange<Double> = 5...28
    /// Fit never makes a narrow screen larger than this.
    static let largestFit = 13.0
    static let step = 1.25

    /// The screen without the spaces and empty lines after its text, which
    /// would only make it wider and longer.
    static func trimmed(_ screen: String) -> String {
        var lines = screen.components(separatedBy: "\n").map { line in
            var line = Substring(line)
            while let last = line.last, last.isWhitespace { line.removeLast() }
            return String(line)
        }
        while lines.last?.isEmpty == true { lines.removeLast() }
        return lines.joined(separator: "\n")
    }

    /// The size at which text that is `width` wide at `size` fits `available`.
    static func fit(width: Double, at size: Double, available: Double) -> Double {
        guard width > 0, available > 0 else { return largestFit }
        // Rounded down, so the last column stays in view.
        let fitting = (size * available / width * 10).rounded(.down) / 10
        return min(max(fitting, sizeRange.lowerBound), largestFit)
    }

    static func clamp(_ size: Double) -> Double {
        guard size.isFinite else { return largestFit }
        return min(max(size, sizeRange.lowerBound), sizeRange.upperBound)
    }
}
