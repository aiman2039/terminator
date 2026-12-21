import Foundation

/// Saved chat text size on this iPhone. System follows the iPhone's text
/// size setting; the others set one size for the chat only.
enum ChatTextSize: String, CaseIterable, Identifiable {
    case system
    case small
    case medium
    case large
    case xLarge
    case xxLarge
    case xxxLarge
    case huge

    var id: String { rawValue }
    private static let key = "chat-text-size"

    var title: String {
        switch self {
        case .system: return "iPhone Setting"
        case .small: return "Small"
        case .medium: return "Medium"
        case .large: return "Default"
        case .xLarge: return "Large"
        case .xxLarge: return "Larger"
        case .xxxLarge: return "Extra Large"
        case .huge: return "Huge"
        }
    }

    static func load(defaults: UserDefaults = .standard) -> ChatTextSize {
        defaults.string(forKey: key).flatMap(ChatTextSize.init(rawValue:)) ?? .system
    }

    func save(defaults: UserDefaults = .standard) {
        defaults.set(rawValue, forKey: Self.key)
    }
}
