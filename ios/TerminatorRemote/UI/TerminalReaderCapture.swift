import SwiftTerm

/// Reads the SwiftTerm buffer as Reader content: the text of every row plus
/// the colors, text styles and OSC 8 links of its cells.
extension TerminalHost.Coordinator {
    /// Full terminal text, including scrollback, with its cell styles.
    func readerContent() -> ReaderContent {
        let term = terminal.getTerminal()
        var lines: [TerminalReaderLine] = []
        if term.isCurrentBufferAlternate {
            for row in 0..<term.rows {
                guard let line = term.getLine(row: row) else { break }
                lines.append(Self.readerLine(line, term: term))
            }
        } else {
            var row = term.buffer.totalLinesTrimmed
            while let line = term.getScrollInvariantLine(row: row) {
                lines.append(Self.readerLine(line, term: term))
                row += 1
            }
            if lines.isEmpty {
                for r in 0..<term.rows {
                    guard let line = term.getLine(row: r) else { break }
                    lines.append(Self.readerLine(line, term: term))
                }
            }
        }
        return TerminalReaderText.build(lines)
    }

    /// One row: its text (the cell after a wide character is skipped, as
    /// `translateToString` does) and its non-plain style runs.
    private static func readerLine(_ line: BufferLine, term: Terminal) -> TerminalReaderLine {
        var text = ""
        var runs: [ReaderRun] = []
        var current = ReaderCellStyle.plain
        var runStart = 0
        var offset = 0
        var previousWide = false
        var lastAttribute: Attribute?
        var lastPayload = false
        var lastStyle = ReaderCellStyle.plain
        let count = line.count
        for col in 0..<count {
            let cell = line[col]
            let character = term.getCharacter(for: cell)
            if previousWide && character == "\u{0}" {
                previousWide = false
                continue
            }
            previousWide = cell.width == 2
            var style: ReaderCellStyle
            if !cell.hasPayload, !lastPayload, let last = lastAttribute, last == cell.attribute {
                style = lastStyle
            } else {
                style = cellStyle(cell)
                lastAttribute = cell.attribute
                lastPayload = cell.hasPayload
                lastStyle = style
            }
            if character == " " || character == "\u{0}", style.blankLooksLike(current) {
                style = current
            }
            if style != current {
                if !current.isPlain, offset > runStart {
                    runs.append(ReaderRun(location: runStart, length: offset - runStart, style: current))
                }
                current = style
                runStart = offset
            }
            text.append(character)
            offset += character.utf16.count
        }
        if !current.isPlain, offset > runStart {
            runs.append(ReaderRun(location: runStart, length: offset - runStart, style: current))
        }
        return TerminalReaderLine(text, wrapped: line.isWrapped, runs: runs)
    }

    private static func cellStyle(_ cell: CharData) -> ReaderCellStyle {
        let attribute = cell.attribute
        var style = ReaderCellStyle()
        style.fg = color(attribute.fg, background: false)
        style.bg = color(attribute.bg, background: true)
        let source = attribute.style
        if source.contains(.bold) { style.flags.insert(.bold) }
        if source.contains(.italic) { style.flags.insert(.italic) }
        if source.contains(.underline) { style.flags.insert(.underline) }
        if source.contains(.dim) { style.flags.insert(.dim) }
        if source.contains(.inverse) { style.flags.insert(.inverse) }
        if source.contains(.crossedOut) { style.flags.insert(.strike) }
        if cell.hasPayload, let payload = cell.getPayload() as? String,
           let split = payload.firstIndex(of: ";") {
            let target = String(payload[payload.index(after: split)...])
            if !target.isEmpty, !target.lowercased().hasPrefix("terminator-mark:") { style.link = target }
        }
        return style
    }

    /// Nil is the default of the slot; the other slot's default is explicit.
    private static func color(_ color: Attribute.Color, background: Bool) -> TermColor? {
        switch color {
        case let .ansi256(code): return .index(code)
        case let .trueColor(red, green, blue): return .rgb(red, green, blue)
        case .defaultColor: return background ? .defaultForeground : nil
        case .defaultInvertedColor: return background ? nil : .defaultBackground
        }
    }
}
