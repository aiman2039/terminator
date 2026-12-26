import Foundation

/// One block of chat markdown. Inline syntax (bold, italic, code, links)
/// stays in the text; `LinkText` renders it.
enum MarkdownBlock: Equatable {
    case heading(level: Int, text: String)
    case paragraph(String)
    /// `marker` is `•` for a bullet or the number with its dot (`3.`).
    case listItem(marker: String, depth: Int, text: String)
    case quote(String)
    case code(language: String, lines: [String])
    case table(MarkdownTable)
    case rule
}

/// A pipe table. Every row has as many cells as the header.
struct MarkdownTable: Equatable {
    enum Alignment: Equatable {
        case leading, center, trailing
    }

    let header: [String]
    let alignments: [Alignment]
    var rows: [[String]] = []

    /// A table starts when `delimiter` (`|---|:-:|`) follows a `header` line
    /// with the same number of cells.
    init?(header: String, delimiter: String) {
        guard header.contains("|"), delimiter.contains("|") else { return nil }
        var alignments: [Alignment] = []
        for cell in Self.cells(delimiter, spans: false) {
            let dashes = cell.drop { $0 == ":" }.prefix { $0 == "-" }
            let left = cell.hasPrefix(":")
            let right = cell.hasSuffix(":")
            guard !dashes.isEmpty, cell == (left ? ":" : "") + dashes + (right ? ":" : "") else { return nil }
            alignments.append(right ? (left ? .center : .trailing) : .leading)
        }
        guard let names = Self.cells(header, count: alignments.count) else { return nil }
        self.header = names
        self.alignments = alignments
    }

    /// Adds a body row: missing cells are empty, extra cells are dropped.
    mutating func append(_ line: String) {
        let cells = (Self.cells(line, count: header.count) ?? Self.cells(line, spans: false)).prefix(header.count)
        rows.append(cells + Array(repeating: "", count: header.count - cells.count))
    }

    /// The cells of a line that must have `count` of them. Agents often write
    /// a pipe in a code span without the `\` that GitHub needs, so when the
    /// plain split does not fit, such a pipe stays in its cell.
    private static func cells(_ line: String, count: Int) -> [String]? {
        [false, true].lazy.map { cells(line, spans: $0) }.first { $0.count == count }
    }

    /// The cells of one trimmed line; `\|` is a literal pipe and `<br>` a
    /// line break, except in a code span. `spans`: a pipe in a code span does
    /// not end the cell.
    private static func cells(_ line: String, spans: Bool) -> [String] {
        var cells = [""]
        var escaped = false
        var closed = false
        let body = line.hasPrefix("|") ? line.dropFirst() : line[...]
        let code = spans ? codeRanges(body) : []
        for index in body.indices {
            let character = body[index]
            closed = false
            if character == "|", escaped || !code.contains(where: { $0.contains(index) }) {
                if escaped {
                    cells[cells.count - 1].removeLast()
                    cells[cells.count - 1].append("|")
                } else {
                    cells.append("")
                    closed = true
                }
                escaped = false
            } else {
                cells[cells.count - 1].append(character)
                escaped = character == "\\" && !escaped
            }
        }
        if closed { cells.removeLast() }
        return cells.map { breakLines($0).trimmingCharacters(in: .whitespacesAndNewlines) }
    }

    /// Matches a whole code span (group 1 is its backticks) or a `<br>`.
    private static let codeOrBreak = try? NSRegularExpression(
        pattern: #"(?<![`\\])(`+)(?!`).*?(?<!`)\1(?!`)|\s*<br\s*/?>\s*"#,
        options: .caseInsensitive
    )

    private static func codeRanges(_ line: Substring) -> [Range<String.Index>] {
        let text = String(line)
        guard let codeOrBreak else { return [] }
        return codeOrBreak.matches(in: text, range: NSRange(text.startIndex..., in: text)).compactMap { match in
            guard match.range(at: 1).location != NSNotFound, let range = Range(match.range, in: text) else { return nil }
            let start = text.distance(from: text.startIndex, to: range.lowerBound)
            let end = text.distance(from: text.startIndex, to: range.upperBound)
            return line.index(line.startIndex, offsetBy: start)..<line.index(line.startIndex, offsetBy: end)
        }
    }

    /// Turns each `<br>` outside code spans into a line break.
    private static func breakLines(_ cell: String) -> String {
        guard let codeOrBreak else { return cell }
        var result = cell
        let matches = codeOrBreak.matches(in: cell, range: NSRange(cell.startIndex..., in: cell))
        for match in matches.reversed() where match.range(at: 1).location == NSNotFound {
            guard let range = Range(match.range, in: result) else { continue }
            result.replaceSubrange(range, with: "\n")
        }
        return result
    }
}

/// How a line of a diff-like code block is tinted.
enum MarkdownDiffKind: Equatable {
    case added, removed, hunk, header
}

/// A small, safe block parser for agent chat: headings, lists, quotes,
/// fenced code, tables and rules. Anything else is a paragraph.
enum MarkdownBlocks {
    static func parse(_ text: String) -> [MarkdownBlock] {
        var blocks: [MarkdownBlock] = []
        var paragraph: [String] = []
        var quote: [String] = []
        var table: MarkdownTable?
        var code: (fence: String, language: String, lines: [String])?

        func flushParagraph() {
            if !paragraph.isEmpty { blocks.append(.paragraph(paragraph.joined(separator: "\n"))) }
            paragraph = []
        }
        func flushQuote() {
            if !quote.isEmpty { blocks.append(.quote(quote.joined(separator: "\n"))) }
            quote = []
        }
        func flushTable() {
            if let open = table { blocks.append(.table(open)) }
            table = nil
        }

        for raw in text.components(separatedBy: "\n") {
            let line = raw.hasSuffix("\r") ? String(raw.dropLast()) : raw
            let trimmed = line.trimmingCharacters(in: .whitespaces)
            if var open = code {
                if trimmed.hasPrefix(open.fence), let mark = open.fence.first, trimmed.allSatisfy({ $0 == mark }) {
                    blocks.append(.code(language: open.language, lines: open.lines))
                    code = nil
                } else {
                    open.lines.append(line)
                    code = open
                }
                continue
            }
            if table != nil {
                if isTableRow(line, trimmed) {
                    table?.append(trimmed)
                    continue
                }
                flushTable()
            }
            if let last = paragraph.last, let open = MarkdownTable(header: last, delimiter: trimmed) {
                paragraph.removeLast()
                flushParagraph()
                table = open
                continue
            }
            if let fence = fence(trimmed) {
                flushParagraph()
                flushQuote()
                let language = trimmed.dropFirst(fence.count).trimmingCharacters(in: .whitespaces)
                code = (fence, language.split(separator: " ").first.map(String.init) ?? "", [])
                continue
            }
            if trimmed.hasPrefix(">") {
                flushParagraph()
                var body = trimmed.dropFirst()
                if body.first == " " { body = body.dropFirst() }
                quote.append(String(body))
                continue
            }
            flushQuote()
            if trimmed.isEmpty {
                flushParagraph()
                continue
            }
            if let heading = heading(trimmed) {
                flushParagraph()
                blocks.append(heading)
            } else if isRule(trimmed) {
                flushParagraph()
                blocks.append(.rule)
            } else if let item = listItem(line) {
                flushParagraph()
                blocks.append(item)
            } else {
                paragraph.append(trimmed)
            }
        }
        if let open = code { blocks.append(.code(language: open.language, lines: open.lines)) }
        flushTable()
        flushParagraph()
        flushQuote()
        return blocks
    }

    /// True when a table shows in `text`, also in a quote.
    static func hasTable(_ text: String) -> Bool {
        guard text.contains("|"), text.contains("-") else { return false }
        return parse(text).contains { block in
            switch block {
            case .table: return true
            case let .quote(inner):
                return parse(inner).contains { if case .table = $0 { return true } else { return false } }
            default: return false
            }
        }
    }

    /// The tint of one line of a diff-like code block.
    static func diffKind(_ line: String) -> MarkdownDiffKind? {
        if line.hasPrefix("+++") || line.hasPrefix("---") || line.hasPrefix("diff --git") { return .header }
        if line.hasPrefix("@@") { return .hunk }
        if line.hasPrefix("+") { return .added }
        if line.hasPrefix("-") { return .removed }
        return nil
    }

    /// True for a `diff`/`patch` block, or one whose lines read like a
    /// unified diff (a hunk header, or only context, `+` and `-` lines with
    /// both kinds present).
    static func isDiff(language: String, lines: [String]) -> Bool {
        let lang = language.lowercased()
        if lang == "diff" || lang == "patch" { return true }
        if !lang.isEmpty { return false }
        if lines.contains(where: { $0.hasPrefix("@@") }) { return true }
        var added = false
        var removed = false
        for line in lines where !line.isEmpty {
            switch diffKind(line) {
            case .added: added = true
            case .removed: removed = true
            case .header, .hunk: break
            case nil: if !line.hasPrefix(" ") { return false }
            }
        }
        return added && removed
    }

    /// A line that continues an open table, not one that starts another block.
    private static func isTableRow(_ line: String, _ trimmed: String) -> Bool {
        trimmed.contains("|") && !trimmed.hasPrefix(">") && fence(trimmed) == nil
            && heading(trimmed) == nil && listItem(line) == nil
    }

    private static func fence(_ trimmed: String) -> String? {
        for marker in ["```", "~~~"] where trimmed.hasPrefix(marker) {
            return String(trimmed.prefix { $0 == marker.first })
        }
        return nil
    }

    private static func heading(_ trimmed: String) -> MarkdownBlock? {
        let hashes = trimmed.prefix { $0 == "#" }
        guard (1...6).contains(hashes.count) else { return nil }
        let rest = trimmed.dropFirst(hashes.count)
        guard rest.isEmpty || rest.first == " " else { return nil }
        var body = rest.trimmingCharacters(in: .whitespaces)
        while body.hasSuffix("#") { body.removeLast() }
        return .heading(level: hashes.count, text: body.trimmingCharacters(in: .whitespaces))
    }

    private static func isRule(_ trimmed: String) -> Bool {
        let compact = trimmed.filter { $0 != " " }
        guard compact.count >= 3, let first = compact.first, "-*_".contains(first) else { return false }
        return compact.allSatisfy { $0 == first }
    }

    private static func listItem(_ line: String) -> MarkdownBlock? {
        let indent = line.prefix { $0 == " " || $0 == "\t" }
        let width = indent.reduce(0) { $0 + ($1 == "\t" ? 4 : 1) }
        let body = line.dropFirst(indent.count)
        let depth = min(width / 2, 6)
        if let first = body.first, "-*+".contains(first), body.dropFirst().first == " " {
            var text = String(body.dropFirst(2))
            for box in ["[ ] ", "[x] ", "[X] "] where text.hasPrefix(box) {
                text = (box == "[ ] " ? "☐ " : "☑ ") + text.dropFirst(box.count)
            }
            return .listItem(marker: "•", depth: depth, text: text)
        }
        let digits = body.prefix { $0.isASCII && $0.isNumber }
        guard (1...9).contains(digits.count) else { return nil }
        let after = body.dropFirst(digits.count)
        guard let mark = after.first, mark == "." || mark == ")", after.dropFirst().first == " " else { return nil }
        return .listItem(marker: "\(digits).", depth: depth, text: String(after.dropFirst(2)))
    }
}
