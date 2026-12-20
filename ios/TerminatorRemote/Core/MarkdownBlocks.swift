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
    case rule
}

/// How a line of a diff-like code block is tinted.
enum MarkdownDiffKind: Equatable {
    case added, removed, hunk, header
}

/// A small, safe block parser for agent chat: headings, lists, quotes,
/// fenced code and rules. Anything else is a paragraph.
enum MarkdownBlocks {
    static func parse(_ text: String) -> [MarkdownBlock] {
        var blocks: [MarkdownBlock] = []
        var paragraph: [String] = []
        var quote: [String] = []
        var code: (fence: String, language: String, lines: [String])?

        func flushParagraph() {
            if !paragraph.isEmpty { blocks.append(.paragraph(paragraph.joined(separator: "\n"))) }
            paragraph = []
        }
        func flushQuote() {
            if !quote.isEmpty { blocks.append(.quote(quote.joined(separator: "\n"))) }
            quote = []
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
        flushParagraph()
        flushQuote()
        return blocks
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
