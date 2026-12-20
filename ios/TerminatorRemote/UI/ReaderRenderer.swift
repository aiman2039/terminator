import UIKit

extension NSAttributedString.Key {
    /// The OSC 8 target of a terminal link; its visible text is the range.
    static let readerTerminalLink = NSAttributedString.Key("TerminatorReaderTerminalLink")
}

/// Builds the Reader's attributed text: terminal output with its cell
/// colors, styles and links, or chat markdown with headings, lists, quotes
/// and code blocks. One renderer serves one Reader style.
@MainActor
final class ReaderRenderer {
    let style: ReaderStyle
    let colors: ReaderColors
    let baseFont: UIFont
    private let project: String?
    private let room: String?
    private var fonts: [UInt8: UIFont] = [:]
    private var cellColors: [ReaderCellStyle: (fg: UIColor?, bg: UIColor?)] = [:]

    init(style: ReaderStyle, fontSize: Double, project: String?, room: String?) {
        self.style = style
        self.project = project
        self.room = room
        colors = ReaderColors.of(style.palette)
        let size = CGFloat(fontSize)
        switch style.face {
        case .mono: baseFont = .monospacedSystemFont(ofSize: size, weight: .regular)
        case .system: baseFont = .systemFont(ofSize: size)
        }
    }

    func paragraph(spacingAfter: CGFloat = 0, indent: CGFloat = 0, hanging: CGFloat = 0) -> NSParagraphStyle {
        let paragraph = NSMutableParagraphStyle()
        paragraph.lineSpacing = CGFloat(style.lineSpacing)
        paragraph.lineBreakMode = style.wrap ? .byWordWrapping : .byClipping
        paragraph.paragraphSpacing = spacingAfter
        paragraph.firstLineHeadIndent = indent
        paragraph.headIndent = indent + hanging
        return paragraph
    }

    // MARK: Terminal

    /// Terminal text: detected links first, then each cell style run on top
    /// (an OSC 8 link wins over a detected one).
    func terminal(_ text: String, runs: [ReaderRun]) -> NSAttributedString {
        let out = NSMutableAttributedString(attributedString: inline(text, markdown: false, font: baseFont))
        guard !runs.isEmpty else { return out }
        let length = out.length
        for run in runs where run.location < length {
            let range = NSRange(location: run.location, length: min(run.length, length - run.location))
            out.addAttributes(attributes(for: run.style), range: range)
        }
        return out
    }

    private func attributes(for cell: ReaderCellStyle) -> [NSAttributedString.Key: Any] {
        var attributes: [NSAttributedString.Key: Any] = [:]
        let traits = cell.flags.intersection([.bold, .italic])
        if !traits.isEmpty {
            attributes[.font] = font(bold: traits.contains(.bold), italic: traits.contains(.italic), base: baseFont)
        }
        let resolved = colors(for: cell)
        var foreground = resolved.fg
        if cell.flags.contains(.dim) { foreground = (foreground ?? colors.text).withAlphaComponent(0.62) }
        if let foreground { attributes[.foregroundColor] = foreground }
        if let background = resolved.bg { attributes[.backgroundColor] = background }
        if cell.flags.contains(.underline) { attributes[.underlineStyle] = NSUnderlineStyle.single.rawValue }
        if cell.flags.contains(.strike) { attributes[.strikethroughStyle] = NSUnderlineStyle.single.rawValue }
        if let target = cell.link, let url = LinkText.linkURL(target, project: project, room: room) {
            attributes[.link] = url
            attributes[.readerTerminalLink] = target
        }
        return attributes
    }

    /// Cell colors on this palette; dynamic for the System palette so they
    /// follow light and dark mode.
    private func colors(for cell: ReaderCellStyle) -> (fg: UIColor?, bg: UIColor?) {
        if let cached = cellColors[cell] { return cached }
        let inverse = cell.flags.contains(.inverse)
        guard cell.fg != nil || cell.bg != nil || inverse else { return (nil, nil) }
        let colors = self.colors
        func resolve(dark: Bool) -> (fg: RGB?, bg: RGB?) {
            let pair = colors.rgb(dark: dark)
            return TerminalColorMap.resolve(
                fg: cell.fg, bg: cell.bg, inverse: inverse, dark: dark,
                text: pair.text, background: pair.background
            )
        }
        let result: (fg: UIColor?, bg: UIColor?)
        if let dark = colors.dark {
            let rgb = resolve(dark: dark)
            result = (rgb.fg.map(Self.color), rgb.bg.map(Self.color))
        } else {
            let light = resolve(dark: false)
            let dark = resolve(dark: true)
            let fg: UIColor? = light.fg == nil && dark.fg == nil ? nil : UIColor { traits in
                let rgb = traits.userInterfaceStyle == .dark ? dark.fg : light.fg
                return rgb.map(Self.color) ?? colors.text.resolvedColor(with: traits)
            }
            let bg: UIColor? = light.bg == nil && dark.bg == nil ? nil : UIColor { traits in
                let rgb = traits.userInterfaceStyle == .dark ? dark.bg : light.bg
                return rgb.map(Self.color) ?? .clear
            }
            result = (fg, bg)
        }
        cellColors[cell] = result
        return result
    }

    private static func color(_ rgb: RGB) -> UIColor {
        UIColor(red: CGFloat(rgb.r), green: CGFloat(rgb.g), blue: CGFloat(rgb.b), alpha: 1)
    }

    // MARK: Markdown

    /// Chat markdown as Reader text. The rendered text hides the syntax.
    func markdown(_ text: String) -> NSAttributedString {
        let out = NSMutableAttributedString()
        let gap = baseFont.pointSize * 0.7
        let blocks = MarkdownBlocks.parse(text)
        for (index, block) in blocks.enumerated() {
            let next = index + 1 < blocks.count ? blocks[index + 1] : nil
            let listContinues: Bool = {
                if case .listItem = block, case .listItem = next { return true }
                return false
            }()
            let after = listContinues ? baseFont.pointSize * 0.25 : gap
            let rendered = render(block, spacingAfter: after)
            out.append(rendered)
            if next != nil {
                // The line break belongs to this block's paragraph.
                let attributes = rendered.length > 0
                    ? rendered.attributes(at: rendered.length - 1, effectiveRange: nil)
                    : [.font: baseFont, .foregroundColor: colors.text, .paragraphStyle: paragraph()]
                var plain = attributes
                plain[.link] = nil
                plain[.backgroundColor] = nil
                out.append(NSAttributedString(string: "\n", attributes: plain))
            }
        }
        return out
    }

    private func render(_ block: MarkdownBlock, spacingAfter: CGFloat) -> NSAttributedString {
        switch block {
        case let .heading(level, text):
            let scale: CGFloat = [1.4, 1.25, 1.12, 1.04, 1, 1][min(max(level, 1), 6) - 1]
            let size = baseFont.pointSize * scale
            let sized = style.face == .mono
                ? UIFont.monospacedSystemFont(ofSize: size, weight: .bold)
                : UIFont.systemFont(ofSize: size, weight: .bold)
            let line = NSMutableAttributedString(attributedString: inline(text, markdown: true, font: sized))
            line.addAttribute(.paragraphStyle, value: paragraph(spacingAfter: spacingAfter * 0.6), range: whole(line))
            return line
        case let .paragraph(text):
            let line = NSMutableAttributedString(attributedString: inline(text, markdown: true, font: baseFont))
            line.addAttribute(.paragraphStyle, value: paragraph(spacingAfter: spacingAfter), range: whole(line))
            return line
        case let .listItem(marker, depth, text):
            let indent = CGFloat(depth) * baseFont.pointSize * 1.2
            let prefix = marker + " "
            let hanging = (prefix as NSString).size(withAttributes: [.font: baseFont]).width
            let line = NSMutableAttributedString(string: prefix, attributes: [
                .font: baseFont,
                .foregroundColor: colors.text.withAlphaComponent(0.7),
            ])
            line.append(inline(text, markdown: true, font: baseFont))
            line.addAttribute(
                .paragraphStyle,
                value: paragraph(spacingAfter: spacingAfter, indent: indent, hanging: hanging),
                range: whole(line)
            )
            return line
        case let .quote(text):
            let bar = NSMutableAttributedString(string: "▍", attributes: [
                .font: baseFont,
                .foregroundColor: colors.link.withAlphaComponent(0.6),
            ])
            let body = NSMutableAttributedString(attributedString: inline(text, markdown: true, font: baseFont))
            body.addAttribute(.foregroundColor, value: colors.text.withAlphaComponent(0.75), range: whole(body))
            bar.append(body)
            let hanging = ("▍" as NSString).size(withAttributes: [.font: baseFont]).width
            bar.addAttribute(.paragraphStyle, value: paragraph(spacingAfter: spacingAfter, hanging: hanging), range: whole(bar))
            return bar
        case let .code(language, lines):
            return codeBlock(language: language, lines: lines, spacingAfter: spacingAfter)
        case .rule:
            return NSAttributedString(string: String(repeating: "─", count: 12), attributes: [
                .font: baseFont,
                .foregroundColor: colors.text.withAlphaComponent(0.35),
                .paragraphStyle: paragraph(spacingAfter: spacingAfter),
            ])
        }
    }

    private func codeBlock(language: String, lines: [String], spacingAfter: CGFloat) -> NSAttributedString {
        let mono = UIFont.monospacedSystemFont(ofSize: baseFont.pointSize * 0.92, weight: .regular)
        let background = codeBackground
        let diff = MarkdownBlocks.isDiff(language: language, lines: lines)
        let out = NSMutableAttributedString()
        let shown = lines.isEmpty ? [""] : lines
        for (index, line) in shown.enumerated() {
            let last = index == shown.count - 1
            var attributes: [NSAttributedString.Key: Any] = [
                .font: mono,
                .foregroundColor: colors.text,
                .backgroundColor: background,
                .paragraphStyle: paragraph(spacingAfter: last ? spacingAfter : 0),
            ]
            if diff, let kind = MarkdownBlocks.diffKind(line) {
                switch kind {
                case .added:
                    attributes[.foregroundColor] = diffColor(added: true)
                    attributes[.backgroundColor] = diffColor(added: true).withAlphaComponent(0.14)
                case .removed:
                    attributes[.foregroundColor] = diffColor(added: false)
                    attributes[.backgroundColor] = diffColor(added: false).withAlphaComponent(0.14)
                case .hunk:
                    attributes[.foregroundColor] = colors.link
                case .header:
                    attributes[.font] = UIFont.monospacedSystemFont(ofSize: mono.pointSize, weight: .semibold)
                }
            }
            // A non-breaking space keeps an empty code line's background.
            let text = (line.isEmpty ? "\u{00A0}" : line) + (last ? "" : "\n")
            out.append(NSAttributedString(string: text, attributes: attributes))
        }
        return out
    }

    private var codeBackground: UIColor {
        colors.text.withAlphaComponent(colors.dark == true ? 0.09 : 0.06)
    }

    private func diffColor(added: Bool) -> UIColor {
        let dark = colors.dark
        func pick(_ isDark: Bool) -> UIColor {
            added
                ? (isDark ? UIColor(red: 0.35, green: 0.82, blue: 0.48, alpha: 1) : UIColor(red: 0.06, green: 0.5, blue: 0.2, alpha: 1))
                : (isDark ? UIColor(red: 1, green: 0.48, blue: 0.45, alpha: 1) : UIColor(red: 0.75, green: 0.13, blue: 0.13, alpha: 1))
        }
        if let dark { return pick(dark) }
        return UIColor { pick($0.userInterfaceStyle == .dark) }
    }

    // MARK: Inline

    /// Inline text with links; `markdown` also renders bold, italic and
    /// code spans (code on a subtle background).
    func inline(_ text: String, markdown: Bool, font: UIFont) -> NSAttributedString {
        let linked = LinkText.attributed(text, project: project, room: room, markdown: markdown)
        let out = NSMutableAttributedString()
        let defaultParagraph = paragraph()
        for run in linked.runs {
            let piece = String(linked.characters[run.range])
            var attributes: [NSAttributedString.Key: Any] = [
                .font: runFont(font, intent: run.inlinePresentationIntent),
                .foregroundColor: colors.text,
                .paragraphStyle: defaultParagraph,
            ]
            if run.inlinePresentationIntent?.contains(.code) == true {
                attributes[.backgroundColor] = codeBackground
            }
            if run.inlinePresentationIntent?.contains(.strikethrough) == true {
                attributes[.strikethroughStyle] = NSUnderlineStyle.single.rawValue
            }
            if let link = run.link { attributes[.link] = link }
            out.append(NSAttributedString(string: piece, attributes: attributes))
        }
        return out
    }

    private func runFont(_ base: UIFont, intent: InlinePresentationIntent?) -> UIFont {
        guard let intent else { return base }
        if intent.contains(.code), style.face == .system {
            return .monospacedSystemFont(ofSize: base.pointSize * 0.92, weight: .regular)
        }
        return font(bold: intent.contains(.stronglyEmphasized), italic: intent.contains(.emphasized), base: base)
    }

    private func font(bold: Bool, italic: Bool, base: UIFont) -> UIFont {
        guard bold || italic else { return base }
        let key = (bold ? 1 : 0) | (italic ? 2 : 0)
        if base === baseFont, let cached = fonts[UInt8(key)] { return cached }
        var traits = base.fontDescriptor.symbolicTraits
        if bold { traits.insert(.traitBold) }
        if italic { traits.insert(.traitItalic) }
        let made = base.fontDescriptor.withSymbolicTraits(traits).map { UIFont(descriptor: $0, size: base.pointSize) } ?? base
        if base === baseFont { fonts[UInt8(key)] = made }
        return made
    }

    private func whole(_ text: NSAttributedString) -> NSRange {
        NSRange(location: 0, length: text.length)
    }
}
