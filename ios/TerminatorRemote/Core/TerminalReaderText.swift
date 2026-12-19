import Foundation

/// One physical terminal row, with the soft-wrap flag SwiftTerm keeps on a
/// continuation row. The reader joins wrapped rows back into logical lines,
/// then trims padding and blank runs for readable native text.
struct TerminalReaderLine: Equatable {
    let text: String
    let wrapped: Bool

    init(_ text: String, wrapped: Bool = false) {
        self.text = text
        self.wrapped = wrapped
    }
}

enum TerminalReaderText {
    /// Cleans rows into readable text: soft-wrapped rows join the line above,
    /// trailing padding is removed, and a run of blank rows becomes one line.
    static func clean(_ raw: [TerminalReaderLine]) -> String {
        var logical: [String] = []
        for row in raw {
            let text = row.text.replacingOccurrences(of: "\u{0}", with: " ")
            if row.wrapped, !logical.isEmpty {
                logical[logical.count - 1] += text
            } else {
                logical.append(text)
            }
        }
        var out: [String] = []
        var blank = false
        for rawLine in logical {
            let line = trimTrailing(rawLine)
            if line.trimmingCharacters(in: .whitespaces).isEmpty {
                if !out.isEmpty && !blank { out.append("") }
                blank = true
            } else {
                blank = false
                out.append(line)
            }
        }
        while out.last == "" { out.removeLast() }
        return out.joined(separator: "\n")
    }

    /// Lines shown in the reader for a copy label or accessibility value.
    static func lineCount(_ text: String) -> Int {
        guard !text.isEmpty else { return 0 }
        return text.reduce(1) { count, character in
            character == "\n" ? count + 1 : count
        }
    }

    private static func trimTrailing(_ line: String) -> String {
        var end = line.endIndex
        while end > line.startIndex {
            let previous = line.index(before: end)
            guard line[previous] == " " || line[previous] == "\t" else { break }
            end = previous
        }
        return String(line[..<end])
    }
}
