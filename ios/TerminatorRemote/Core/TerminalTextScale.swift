import Foundation

/// Saved terminal text size on this iPhone. Sizes scale the 13 pt terminal
/// font; the phone reflows the PTY to the resulting columns.
struct TerminalTextScale {
    static let baseFont: Double = 13
    static let presets: [Double] = [0.5, 0.75, 1, 1.25, 1.5, 2]
    private static let key = "terminal-text-scale"

    static func load(defaults: UserDefaults = .standard) -> Double {
        let value = defaults.double(forKey: key)
        return presets.contains(value) ? value : 1
    }

    static func save(_ scale: Double, defaults: UserDefaults = .standard) {
        defaults.set(presets.contains(scale) ? scale : 1, forKey: key)
    }

    static func snapped(_ scale: Double) -> Double {
        presets.min { abs($0 - scale) < abs($1 - scale) } ?? 1
    }

    static func label(_ scale: Double) -> String {
        "\(Int((scale * 100).rounded()))%"
    }
}
