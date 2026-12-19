import Foundation

/// Keys of the bar above the keyboard. Each one is explicit input, like a
/// key typed on the computer.
enum BarKey: String, CaseIterable, Identifiable {
    case escape = "Esc"
    case tab = "Tab"
    case control = "Ctrl"
    case up = "↑"
    case down = "↓"
    case left = "←"
    case right = "→"
    case interrupt = "^C"
    case pipe = "|"
    case tilde = "~"
    case slash = "/"

    var id: String { rawValue }

    /// Explicit VoiceOver name. Glyphs and the Ctrl latch never rely on the
    /// visible key cap text.
    var accessibilityLabel: String {
        switch self {
        case .escape: return "Escape"
        case .tab: return "Tab"
        case .control: return "Control"
        case .up: return "Arrow up"
        case .down: return "Arrow down"
        case .left: return "Arrow left"
        case .right: return "Arrow right"
        case .interrupt: return "Interrupt"
        case .pipe: return "Pipe"
        case .tilde: return "Tilde"
        case .slash: return "Slash"
        }
    }

    var accessibilityHint: String {
        switch self {
        case .control: return "Sends the next typed key with Control."
        case .interrupt: return "Sends Control C to stop the program."
        case .escape: return "Sends Escape."
        case .tab: return "Sends Tab."
        default: return "Sends this key to the computer."
        }
    }

    /// The bytes this key sends; `nil` for the Ctrl latch. Arrows follow the
    /// program's cursor-key mode (`applicationCursor`).
    func bytes(applicationCursor: Bool = false) -> Data? {
        let csi = applicationCursor ? "\u{1b}O" : "\u{1b}["
        switch self {
        case .escape: return Data([0x1b])
        case .tab: return Data([0x09])
        case .control: return nil
        case .up: return Data((csi + "A").utf8)
        case .down: return Data((csi + "B").utf8)
        case .right: return Data((csi + "C").utf8)
        case .left: return Data((csi + "D").utf8)
        case .interrupt: return Data([0x03])
        case .pipe: return Data("|".utf8)
        case .tilde: return Data("~".utf8)
        case .slash: return Data("/".utf8)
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
        default: return data
        }
    }
}
