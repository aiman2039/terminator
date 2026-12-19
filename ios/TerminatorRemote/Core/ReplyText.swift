import Foundation

/// Reply rules: one line, at most 2 KiB of UTF-8, control characters removed.
/// The daemon types the text without Enter; it checks the same rules again.
enum ReplyText {
    static let maxBytes = 2048

    /// Control characters (newlines and tabs included), invisible format/BiDi
    /// characters and Unicode line breaks.
    private static let removed: Set<Unicode.GeneralCategory> = [.control, .format, .lineSeparator, .paragraphSeparator]

    static func sanitize(_ text: String) -> String {
        var scalars = String.UnicodeScalarView()
        for scalar in text.unicodeScalars where !removed.contains(scalar.properties.generalCategory) {
            scalars.append(scalar)
        }
        return truncate(String(scalars))
    }

    static func byteCount(_ text: String) -> Int {
        text.utf8.count
    }

    /// Cuts on a character boundary so the UTF-8 form fits `maxBytes`.
    private static func truncate(_ text: String) -> String {
        guard text.utf8.count > maxBytes else { return text }
        var out = ""
        var used = 0
        for character in text {
            let size = String(character).utf8.count
            if used + size > maxBytes { break }
            out.append(character)
            used += size
        }
        return out
    }
}
