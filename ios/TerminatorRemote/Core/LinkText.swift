import Foundation

/// Detects URLs and `path:line` text and makes them tappable while keeping
/// inline markdown. `terminator-mark:` links are left untouched.
enum LinkText {
    private static let pattern =
        #"(?:https?|terminator|[A-Za-z][A-Za-z0-9+.-]*):\/\/[^\s<>"']+|(?:mailto|tel):[^\s<>"']+|(?:[A-Za-z0-9_.@+-]+\/)*[A-Za-z0-9_.@+-]+\.[A-Za-z0-9_-]+:\d+(?::\d+)?"#

    static func attributed(_ text: String, project: String?, room: String?) -> AttributedString {
        let options = AttributedString.MarkdownParsingOptions(interpretedSyntax: .inlineOnlyPreservingWhitespace)
        var result = (try? AttributedString(markdown: text, options: options)) ?? AttributedString(text)
        let plain = String(result.characters)
        guard let regex = try? NSRegularExpression(pattern: pattern) else { return result }
        let ns = plain as NSString
        let matches = regex.matches(in: plain, range: NSRange(location: 0, length: ns.length))
        for match in matches {
            guard let range = Range(match.range, in: plain) else { continue }
            let token = String(plain[range])
            if token.lowercased().hasPrefix("terminator-mark:") { continue }
            guard let url = linkURL(token, project: project, room: room) else { continue }
            let lower = plain.distance(from: plain.startIndex, to: range.lowerBound)
            let upper = plain.distance(from: plain.startIndex, to: range.upperBound)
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
