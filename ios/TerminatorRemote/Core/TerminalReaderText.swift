import Foundation

/// One physical terminal row, with the soft-wrap flag SwiftTerm keeps on a
/// continuation row and the style runs of its cells (UTF-16, row-local).
/// The reader joins wrapped rows back into logical lines, then trims padding
/// and blank runs for readable native text.
struct TerminalReaderLine: Equatable {
    let text: String
    let wrapped: Bool
    let runs: [ReaderRun]

    init(_ text: String, wrapped: Bool = false, runs: [ReaderRun] = []) {
        self.text = text
        self.wrapped = wrapped
        self.runs = runs
    }
}

enum TerminalReaderText {
    /// Cleans rows into readable text: soft-wrapped rows join the line above,
    /// trailing padding is removed, and a run of blank rows becomes one line.
    static func clean(_ raw: [TerminalReaderLine]) -> String {
        build(raw).text
    }

    /// `clean`, keeping each cell style on the text it belongs to.
    static func build(_ raw: [TerminalReaderLine]) -> ReaderContent {
        var logical: [(text: String, runs: [ReaderRun])] = []
        for row in raw {
            let text = row.text.replacingOccurrences(of: "\u{0}", with: " ")
            if row.wrapped, !logical.isEmpty {
                let shift = logical[logical.count - 1].text.utf16.count
                logical[logical.count - 1].text += text
                logical[logical.count - 1].runs += row.runs.map { run in
                    var moved = run
                    moved.location += shift
                    return moved
                }
            } else {
                logical.append((text, row.runs))
            }
        }
        var out: [(text: String, runs: [ReaderRun])] = []
        var blank = false
        for line in logical {
            let trimmed = trimTrailing(line.text)
            if trimmed.trimmingCharacters(in: .whitespaces).isEmpty {
                if !out.isEmpty && !blank { out.append(("", [])) }
                blank = true
            } else {
                blank = false
                out.append((trimmed, ReaderRuns.slice(line.runs, from: 0, to: trimmed.utf16.count)))
            }
        }
        while out.last?.text == "" { out.removeLast() }
        var text = ""
        var runs: [ReaderRun] = []
        var offset = 0
        for (index, line) in out.enumerated() {
            if index > 0 {
                text += "\n"
                offset += 1
            }
            text += line.text
            for run in line.runs {
                runs.append(ReaderRun(location: run.location + offset, length: run.length, style: run.style))
            }
            offset += line.text.utf16.count
        }
        return ReaderContent(text: text, runs: runs)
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
