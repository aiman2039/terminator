import Foundation

/// Keys of the bar above the keyboard. Each one is explicit input, like a
/// key typed on the computer.
enum BarKey: String, CaseIterable, Identifiable {
    case escape = "Esc"
    case shiftTab = "⇧Tab"
    case tab = "Tab"
    case control = "Ctrl"
    case interrupt = "^C"
    case up = "↑"
    case down = "↓"
    case left = "←"
    case right = "→"
    case reverseSearch = "^R"
    case endOfInput = "^D"
    case pipe = "|"
    case tilde = "~"
    case slash = "/"
    case home = "Home"
    case end = "End"
    case pageUp = "PgUp"
    case pageDown = "PgDn"

    var id: String { rawValue }

    /// Explicit VoiceOver name. Glyphs and the Ctrl latch never rely on the
    /// visible key cap text.
    var accessibilityLabel: String {
        switch self {
        case .escape: return "Escape"
        case .shiftTab: return "Shift Tab"
        case .tab: return "Tab"
        case .control: return "Control"
        case .interrupt: return "Interrupt"
        case .up: return "Arrow up"
        case .down: return "Arrow down"
        case .left: return "Arrow left"
        case .right: return "Arrow right"
        case .reverseSearch: return "Control R"
        case .endOfInput: return "Control D"
        case .pipe: return "Pipe"
        case .tilde: return "Tilde"
        case .slash: return "Slash"
        case .home: return "Home"
        case .end: return "End"
        case .pageUp: return "Page up"
        case .pageDown: return "Page down"
        }
    }

    var accessibilityHint: String {
        switch self {
        case .control: return "Sends the next key with Control, typed or from this bar."
        case .interrupt: return "Sends Control C to stop the program."
        case .shiftTab: return "Sends Shift Tab. Agents use it to switch modes."
        case .reverseSearch: return "Sends Control R to search history."
        case .endOfInput: return "Sends Control D. It can end the shell."
        case .escape: return "Sends Escape."
        case .tab: return "Sends Tab."
        default: return "Sends this key to the computer."
        }
    }

    /// The bytes this key sends; `nil` for the Ctrl latch. Arrows, Home and
    /// End follow the program's cursor-key mode (`applicationCursor`). With
    /// `control`, arrows and paging keys send their Control form and symbols
    /// their control code.
    func bytes(applicationCursor: Bool = false, control: Bool = false) -> Data? {
        let csi = "\u{1b}["
        let cursor = applicationCursor ? "\u{1b}O" : csi
        func arrow(_ final: String) -> Data {
            Data((control ? csi + "1;5" + final : cursor + final).utf8)
        }
        switch self {
        case .escape: return Data([0x1b])
        case .shiftTab: return Data((csi + "Z").utf8)
        case .tab: return Data([0x09])
        case .control: return nil
        case .interrupt: return Data([0x03])
        case .up: return arrow("A")
        case .down: return arrow("B")
        case .right: return arrow("C")
        case .left: return arrow("D")
        case .home: return arrow("H")
        case .end: return arrow("F")
        case .pageUp: return Data((csi + (control ? "5;5~" : "5~")).utf8)
        case .pageDown: return Data((csi + (control ? "6;5~" : "6~")).utf8)
        case .reverseSearch: return Data([0x12])
        case .endOfInput: return Data([0x04])
        case .pipe, .tilde, .slash:
            let data = Data(rawValue.utf8)
            return control ? ControlKey.apply(data) : data
        }
    }

    /// Ctrl changes this key, so it uses up the latch. Other bar keys leave
    /// the latch on for the next key.
    var usesControl: Bool {
        switch self {
        case .up, .down, .left, .right, .home, .end, .pageUp, .pageDown, .pipe, .tilde, .slash: return true
        default: return false
        }
    }
}

enum ControlKey {
    /// The Ctrl form of typed bytes: a letter or one of `@[\]^_` becomes its
    /// control code; other input is unchanged.
    static func apply(_ data: Data) -> Data {
        guard data.count == 1, let byte = data.first else { return data }
        switch byte {
        case UInt8(ascii: "a")...UInt8(ascii: "z"): return Data([byte - UInt8(ascii: "a") + 1])
        case UInt8(ascii: "@")...UInt8(ascii: "_"): return Data([byte - UInt8(ascii: "@")])
        case UInt8(ascii: " "): return Data([0])
        case UInt8(ascii: "/"): return Data([0x1F])
        case UInt8(ascii: "|"): return Data([0x1C])
        case UInt8(ascii: "~"): return Data([0x1E])
        case UInt8(ascii: "?"): return Data([0x7F])
        default: return data
        }
    }
}
