import Foundation

/// How the terminal Reader shows text on this iPhone. Terminal output reads
/// best unwrapped and monospaced, so those are the defaults.
struct ReaderStyle: Codable, Equatable {
    enum Palette: String, Codable, CaseIterable, Identifiable {
        case system
        case light
        case sepia
        case dark
        case terminal

        var id: String { rawValue }

        var title: String {
            switch self {
            case .system: return "Auto"
            case .light: return "Light"
            case .sepia: return "Sepia"
            case .dark: return "Dark"
            case .terminal: return "Terminal"
            }
        }
    }

    enum Face: String, Codable, CaseIterable, Identifiable {
        case mono
        case system

        var id: String { rawValue }

        var title: String {
            switch self {
            case .mono: return "Monospaced"
            case .system: return "System"
            }
        }
    }

    static let sizeRange: ClosedRange<Double> = 9...28
    static let spacingRange: ClosedRange<Double> = 0...10

    var fontSize: Double
    var wrap: Bool
    var palette: Palette
    var face: Face
    var lineSpacing: Double

    static let defaults = ReaderStyle(fontSize: 12, wrap: false, palette: .system, face: .mono, lineSpacing: 2)

    /// Keeps every value in range, so a saved or pinched value is always usable.
    func clamped() -> ReaderStyle {
        var out = self
        out.fontSize = Self.clampSize(fontSize)
        out.lineSpacing = min(max(lineSpacing, Self.spacingRange.lowerBound), Self.spacingRange.upperBound)
        return out
    }

    /// Sizes snap to whole points so a pinch does not relayout on every frame.
    static func clampSize(_ value: Double) -> Double {
        guard value.isFinite else { return sizeRange.lowerBound }
        return min(max(value.rounded(), sizeRange.lowerBound), sizeRange.upperBound)
    }

    /// The key from when chat had its own Reader, so saved styles carry over.
    private static let key = "reader-style.terminal"

    static func load(defaults store: UserDefaults = .standard) -> ReaderStyle {
        guard let data = store.data(forKey: key),
              let saved = try? JSONDecoder().decode(ReaderStyle.self, from: data)
        else { return defaults }
        return saved.clamped()
    }

    func save(defaults store: UserDefaults = .standard) {
        guard let data = try? JSONEncoder().encode(clamped()) else { return }
        store.set(data, forKey: Self.key)
    }
}
