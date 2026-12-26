import Foundation

/// Detects URLs and `path:line` text and makes them tappable while keeping
/// inline markdown. `terminator-mark:` links are left untouched.
enum LinkText {
    private static let pattern =
        #"(?:https?|terminator|[A-Za-z][A-Za-z0-9+.-]*):\/\/[^\s<>"']+|(?:mailto|tel):[^\s<>"']+|(?:[A-Za-z0-9_.@+-]+\/)*[A-Za-z0-9_.@+-]+\.[A-Za-z0-9_-]+:\d+(?::\d+)?"#

    /// `markdown: false` keeps the text exactly as typed (terminal output),
    /// only adding links.
    static func attributed(
        _ text: String,
        project: String?,
        room: String?,
        markdown: Bool = true
    ) -> AttributedString {
        // Never keep a hidden Markdown target such as `[trusted](https://evil)`.
        // Rewrite inline Markdown links to show the full target URL+scheme as
        // visible text, then link only visible URL tokens below.
        var result = markdown ? SafeMarkdown.render(showingMarkdownTargets(text)) : AttributedString(text)
        let plain = String(result.characters)
        guard let regex = try? NSRegularExpression(pattern: pattern) else { return result }
        let ns = plain as NSString
        let matches = regex.matches(in: plain, range: NSRange(location: 0, length: ns.length))
        for match in matches {
            guard let range = Range(match.range, in: plain) else { continue }
            var token = String(plain[range])
            while let last = token.last, ".,;:!?".contains(last) { token.removeLast() }
            if token.lowercased().hasPrefix("terminator-mark:") { continue }
            guard let url = linkURL(token, project: project, room: room) else { continue }
            let lower = plain.distance(from: plain.startIndex, to: range.lowerBound)
            let upper = lower + token.count
            guard let attrStart = result.characters.index(
                result.characters.startIndex, offsetBy: lower, limitedBy: result.characters.endIndex
            ), let attrEnd = result.characters.index(
                attrStart, offsetBy: upper - lower, limitedBy: result.characters.endIndex
            ) else { continue }
            let attrRange = attrStart..<attrEnd
            if result[attrRange].link != nil { continue }
            result[attrRange].link = url
        }
        return result
    }

    /// Replaces `[label](target)` with `label target ` so the target is visible
    /// before any link activation. The space that ends the target goes after
    /// a closing `**`, `_` or `~~`: markdown ignores one with a space before it.
    private static func showingMarkdownTargets(_ text: String) -> String {
        let pattern = #"\[([^\]]*)\]\(([^)\s]+)\)([*_~]++(?![\p{L}\p{N}\[`]))?"#
        guard let regex = try? NSRegularExpression(pattern: pattern) else { return text }
        var result = text
        let ns = result as NSString
        let matches = regex.matches(in: result, range: NSRange(location: 0, length: ns.length))
        for match in matches.reversed() {
            guard match.numberOfRanges >= 3 else { continue }
            let label = ns.substring(with: match.range(at: 1))
            let target = ns.substring(with: match.range(at: 2))
            let closing = match.range(at: 3).location == NSNotFound ? "" : ns.substring(with: match.range(at: 3))
            let replacement = (label.isEmpty ? target : "\(label) \(target)") + closing + " "
            if let range = Range(match.range, in: result) {
                result.replaceSubrange(range, with: replacement)
            }
        }
        return result
    }

    /// A URL for a detected token: a direct URL or a `terminator://file` route.
    static func linkURL(_ token: String, project: String?, room: String?) -> URL? {
        if let file = LinkRouter.parsePathLine(token, project: project, room: room) {
            return fileURL(file)
        }
        if let url = URL(string: token), let scheme = url.scheme?.lowercased(), !scheme.isEmpty {
            return url
        }
        return nil
    }

    private static func fileURL(_ file: FileReference) -> URL? {
        var components = URLComponents()
        components.scheme = "terminator"
        components.host = "file"
        var items: [URLQueryItem] = [URLQueryItem(name: "path", value: file.path)]
        if let project = file.project { items.append(URLQueryItem(name: "project", value: project)) }
        if let room = file.room { items.append(URLQueryItem(name: "room", value: room)) }
        if let line = file.line { items.append(URLQueryItem(name: "line", value: String(line))) }
        if let column = file.column { items.append(URLQueryItem(name: "column", value: String(column))) }
        components.queryItems = items
        return components.url
    }
}
