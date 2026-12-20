import Foundation

/// An sRGB color with 0...1 components.
struct RGB: Equatable, Hashable {
    var r: Double
    var g: Double
    var b: Double

    init(_ r: Double, _ g: Double, _ b: Double) {
        self.r = r
        self.g = g
        self.b = b
    }

    init(bytes r: UInt8, _ g: UInt8, _ b: UInt8) {
        self.init(Double(r) / 255, Double(g) / 255, Double(b) / 255)
    }

    static let black = RGB(0, 0, 0)
    static let white = RGB(1, 1, 1)

    /// WCAG relative luminance.
    var luminance: Double {
        func linear(_ c: Double) -> Double {
            c <= 0.039_28 ? c / 12.92 : pow((c + 0.055) / 1.055, 2.4)
        }
        return 0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
    }

    /// WCAG contrast ratio, 1...21.
    func contrast(with other: RGB) -> Double {
        let a = luminance + 0.05
        let b = other.luminance + 0.05
        return max(a, b) / min(a, b)
    }
}

/// A color a terminal cell asked for. Nil in a cell style means the
/// palette's default for that slot.
enum TermColor: Hashable {
    /// ANSI 16 (0–15), the 6×6×6 cube (16–231) or the gray ramp (232–255).
    case index(UInt8)
    case rgb(UInt8, UInt8, UInt8)
    /// The default foreground or background used in the other slot
    /// (SwiftTerm's inverted default).
    case defaultForeground
    case defaultBackground
}

/// Maps terminal colors to the Reader palette: the ANSI 16 differ for dark
/// and light backgrounds, and a color too close to its background falls
/// back to one that can be read.
enum TerminalColorMap {
    /// Text below this contrast with its background is replaced.
    static let minimumContrast = 2.0

    private static let darkANSI: [(UInt8, UInt8, UInt8)] = [
        (0x00, 0x00, 0x00), (0xCD, 0x31, 0x31), (0x0D, 0xBC, 0x79), (0xE5, 0xE5, 0x10),
        (0x24, 0x72, 0xC8), (0xBC, 0x3F, 0xBC), (0x11, 0xA8, 0xCD), (0xE5, 0xE5, 0xE5),
        (0x66, 0x66, 0x66), (0xF1, 0x4C, 0x4C), (0x23, 0xD1, 0x8B), (0xF5, 0xF5, 0x43),
        (0x3B, 0x8E, 0xEA), (0xD6, 0x70, 0xD6), (0x29, 0xB8, 0xDB), (0xFF, 0xFF, 0xFF),
    ]

    private static let lightANSI: [(UInt8, UInt8, UInt8)] = [
        (0x00, 0x00, 0x00), (0xCD, 0x31, 0x31), (0x00, 0x8A, 0x00), (0x94, 0x7B, 0x00),
        (0x04, 0x51, 0xA5), (0xBC, 0x05, 0xBC), (0x05, 0x7E, 0x9C), (0x55, 0x55, 0x55),
        (0x66, 0x66, 0x66), (0xCD, 0x31, 0x31), (0x14, 0x9E, 0x14), (0x9A, 0x8C, 0x00),
        (0x04, 0x51, 0xA5), (0xBC, 0x05, 0xBC), (0x05, 0x98, 0xBC), (0xA5, 0xA5, 0xA5),
    ]

    private static let cubeLevels: [UInt8] = [0, 95, 135, 175, 215, 255]

    /// The RGB of a color; the defaults are the palette text and background.
    static func rgb(_ color: TermColor, dark: Bool, text: RGB, background: RGB) -> RGB {
        switch color {
        case let .index(code):
            let i = Int(code)
            if i < 16 {
                let c = (dark ? darkANSI : lightANSI)[i]
                return RGB(bytes: c.0, c.1, c.2)
            }
            if i < 232 {
                let n = i - 16
                return RGB(bytes: cubeLevels[n / 36], cubeLevels[(n / 6) % 6], cubeLevels[n % 6])
            }
            let gray = UInt8(8 + (i - 232) * 10)
            return RGB(bytes: gray, gray, gray)
        case let .rgb(r, g, b):
            return RGB(bytes: r, g, b)
        case .defaultForeground:
            return text
        case .defaultBackground:
            return background
        }
    }

    /// Foreground and background of one cell on the Reader. Nil keeps the
    /// palette default for that slot. Inverse swaps the two; a foreground
    /// that cannot be read on its background becomes the palette text (on
    /// the palette background) or black or white (on a cell background).
    static func resolve(
        fg: TermColor?,
        bg: TermColor?,
        inverse: Bool,
        dark: Bool,
        text: RGB,
        background: RGB
    ) -> (fg: RGB?, bg: RGB?) {
        func map(_ color: TermColor?) -> RGB? {
            color.map { rgb($0, dark: dark, text: text, background: background) }
        }
        var front = map(fg)
        var back = map(bg)
        if inverse {
            let swappedFront = back ?? background
            back = front ?? text
            front = swappedFront
        }
        let behind = back ?? background
        if let shown = front, shown.contrast(with: behind) < minimumContrast {
            front = back == nil ? nil : bestText(on: behind)
        } else if front == nil, let back, text.contrast(with: back) < minimumContrast {
            front = bestText(on: back)
        }
        return (front, back)
    }

    /// Black or white, whichever reads better on `background`.
    static func bestText(on background: RGB) -> RGB {
        RGB.black.contrast(with: background) >= RGB.white.contrast(with: background) ? .black : .white
    }
}
