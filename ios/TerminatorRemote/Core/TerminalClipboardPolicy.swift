import Foundation

/// OSC 52 clipboard writes from a remote terminal are off by default. Even
/// when the user opts in, only a Full control stream may set the clipboard,
/// the decoded payload must be valid UTF-8 within a small limit, and the
/// pasteboard write is local-only (never Universal Clipboard).
enum TerminalClipboardPolicy {
    static let optInKey = "allowTerminalClipboardWrite"
    static let maxBytes = 64 * 1024

    static var isOptedIn: Bool {
        UserDefaults.standard.bool(forKey: optInKey)
    }

    static func text(content: Data, fullControl: Bool, optedIn: Bool) -> String? {
        guard fullControl, optedIn, !content.isEmpty, content.count <= maxBytes else { return nil }
        guard let text = String(data: content, encoding: .utf8), !text.isEmpty else { return nil }
        return text
    }
}
