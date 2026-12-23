import UIKit

extension NSAttributedString.Key {
    /// The OSC 8 target of a terminal link; its visible text is the range.
    static let readerTerminalLink = NSAttributedString.Key("TerminatorReaderTerminalLink")
}

/// Builds the Reader's attributed text: terminal output with its cell
/// colors, styles and links. One renderer serves one Reader style.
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

    func paragraph() -> NSParagraphStyle {
        let paragraph = NSMutableParagraphStyle()
        paragraph.lineSpacing = CGFloat(style.lineSpacing)
        paragraph.lineBreakMode = style.wrap ? .byWordWrapping : .byClipping
        return paragraph
    }

    // MARK: Terminal

    /// Terminal text: detected links first, then each cell style run on top
    /// (an OSC 8 link wins over a detected one).
    func terminal(_ text: String, runs: [ReaderRun]) -> NSAttributedString {
        let out = NSMutableAttributedString(attributedString: linked(text))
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

    // MARK: Links

    /// Plain text in the base font with its detected links.
    private func linked(_ text: String) -> NSAttributedString {
        let linked = LinkText.attributed(text, project: project, room: room, markdown: false)
        let out = NSMutableAttributedString()
        let defaultParagraph = paragraph()
        for run in linked.runs {
            var attributes: [NSAttributedString.Key: Any] = [
                .font: baseFont,
                .foregroundColor: colors.text,
                .paragraphStyle: defaultParagraph,
            ]
            if let link = run.link { attributes[.link] = link }
            out.append(NSAttributedString(string: String(linked.characters[run.range]), attributes: attributes))
        }
        return out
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
}
