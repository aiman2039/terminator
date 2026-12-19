import SwiftUI
import UIKit

/// Shared semantic color tokens. Each token has light, dark and increased
/// contrast values so status never depends on one fixed color.
enum Theme {
    static let tapTarget: CGFloat = 44

    enum Radius {
        static let card: CGFloat = 16
        static let small: CGFloat = 10
        static let button: CGFloat = 12
        static let badge: CGFloat = 8
    }

    enum Spacing {
        static let tight: CGFloat = 4
        static let small: CGFloat = 8
        static let medium: CGFloat = 12
        static let large: CGFloat = 16
        static let section: CGFloat = 24
    }

    // MARK: Surfaces

    static let background = adaptive(
        light: rgb(242, 242, 247), dark: rgb(0, 0, 0),
        highLight: rgb(255, 255, 255), highDark: rgb(0, 0, 0)
    )
    static let groupedBackground = background
    static let surface = adaptive(
        light: rgb(255, 255, 255), dark: rgb(28, 28, 30),
        highLight: rgb(255, 255, 255), highDark: rgb(44, 44, 46)
    )
    static let surfaceSecondary = adaptive(
        light: rgb(248, 248, 250), dark: rgb(44, 44, 46),
        highLight: rgb(238, 238, 242), highDark: rgb(58, 58, 60)
    )
    static let surfaceElevated = adaptive(
        light: rgb(255, 255, 255), dark: rgb(36, 36, 38),
        highLight: rgb(255, 255, 255), highDark: rgb(54, 54, 58)
    )
    static let separator = adaptive(
        light: rgb(198, 198, 200), dark: rgb(84, 84, 88),
        highLight: rgb(120, 120, 128), highDark: rgb(150, 150, 155)
    )
    static let cardBorder = adaptive(
        light: rgba(0, 0, 0, 0.08), dark: rgba(255, 255, 255, 0.12),
        highLight: rgba(0, 0, 0, 0.28), highDark: rgba(255, 255, 255, 0.32)
    )

    // MARK: Text

    static let textPrimary = adaptive(
        light: rgb(0, 0, 0), dark: rgb(255, 255, 255),
        highLight: rgb(0, 0, 0), highDark: rgb(255, 255, 255)
    )
    static let textSecondary = adaptive(
        light: rgb(60, 60, 67), dark: rgb(174, 174, 178),
        highLight: rgb(30, 30, 34), highDark: rgb(220, 220, 225)
    )
    static let textTertiary = adaptive(
        light: rgb(99, 99, 106), dark: rgb(142, 142, 147),
        highLight: rgb(70, 70, 76), highDark: rgb(186, 186, 192)
    )

    // MARK: Semantic colors

    static let accent = adaptive(
        light: rgb(0, 112, 235), dark: rgb(64, 156, 255),
        highLight: rgb(0, 84, 190), highDark: rgb(120, 185, 255)
    )
    static let success = adaptive(
        light: rgb(0, 122, 62), dark: rgb(72, 210, 114),
        highLight: rgb(0, 94, 46), highDark: rgb(120, 240, 150)
    )
    static let warning = adaptive(
        light: rgb(166, 94, 0), dark: rgb(255, 186, 84),
        highLight: rgb(128, 68, 0), highDark: rgb(255, 212, 140)
    )
    static let danger = adaptive(
        light: rgb(196, 30, 30), dark: rgb(255, 96, 86),
        highLight: rgb(150, 0, 0), highDark: rgb(255, 150, 140)
    )
    static let info = adaptive(
        light: rgb(0, 98, 176), dark: rgb(110, 210, 255),
        highLight: rgb(0, 70, 136), highDark: rgb(160, 228, 255)
    )

    // MARK: Tinted backgrounds

    static let accentBackground = adaptive(
        light: rgba(0, 112, 235, 0.12), dark: rgba(64, 156, 255, 0.18),
        highLight: rgba(0, 84, 190, 0.20), highDark: rgba(120, 185, 255, 0.26)
    )
    static let successBackground = adaptive(
        light: rgba(0, 122, 62, 0.12), dark: rgba(72, 210, 114, 0.18),
        highLight: rgba(0, 94, 46, 0.20), highDark: rgba(120, 240, 150, 0.26)
    )
    static let warningBackground = adaptive(
        light: rgba(166, 94, 0, 0.14), dark: rgba(255, 186, 84, 0.20),
        highLight: rgba(128, 68, 0, 0.22), highDark: rgba(255, 212, 140, 0.28)
    )
    static let dangerBackground = adaptive(
        light: rgba(196, 30, 30, 0.12), dark: rgba(255, 96, 86, 0.20),
        highLight: rgba(150, 0, 0, 0.20), highDark: rgba(255, 150, 140, 0.28)
    )
    static let infoBackground = adaptive(
        light: rgba(0, 98, 176, 0.12), dark: rgba(110, 210, 255, 0.18),
        highLight: rgba(0, 70, 136, 0.20), highDark: rgba(160, 228, 255, 0.26)
    )
    static let neutralBackground = surfaceSecondary

    // MARK: Terminal and code

    /// The terminal stays dark in both appearances, as SwiftTerm draws it.
    static let terminalBackground = Color(red: 0.043, green: 0.063, blue: 0.09)
    static let terminalForeground = Color(red: 0.86, green: 0.91, blue: 0.96)
    static let terminalSurface = Color(red: 0.09, green: 0.12, blue: 0.16)
    static let codeBackground = adaptive(
        light: rgb(242, 242, 247), dark: rgb(30, 30, 32),
        highLight: rgb(232, 232, 238), highDark: rgb(46, 46, 50)
    )

    // MARK: Chat

    static let bubbleUser = adaptive(
        light: rgba(0, 112, 235, 0.16), dark: rgba(64, 156, 255, 0.22),
        highLight: rgba(0, 84, 190, 0.22), highDark: rgba(120, 185, 255, 0.30)
    )
    static let bubbleAssistant = surfaceSecondary

    // MARK: Diff

    static let diffAddedBackground = adaptive(
        light: rgb(218, 247, 226), dark: rgb(18, 58, 34),
        highLight: rgb(190, 238, 204), highDark: rgb(12, 82, 44)
    )
    static let diffRemovedBackground = adaptive(
        light: rgb(255, 226, 226), dark: rgb(68, 24, 24),
        highLight: rgb(255, 202, 202), highDark: rgb(96, 22, 22)
    )
    static let diffAddedText = adaptive(
        light: rgb(0, 92, 42), dark: rgb(132, 240, 162),
        highLight: rgb(0, 70, 30), highDark: rgb(176, 255, 196)
    )
    static let diffRemovedText = adaptive(
        light: rgb(150, 18, 18), dark: rgb(255, 152, 142),
        highLight: rgb(110, 0, 0), highDark: rgb(255, 196, 190)
    )
    static let diffHunkBackground = adaptive(
        light: rgb(232, 238, 250), dark: rgb(30, 40, 58),
        highLight: rgb(214, 224, 244), highDark: rgb(42, 56, 80)
    )

    // MARK: Helpers

    /// Theme animation that becomes nil when Reduce Motion is on.
    static func animation(_ reduceMotion: Bool) -> Animation? {
        reduceMotion ? nil : .default
    }

    private static func adaptive(
        light: UIColor, dark: UIColor, highLight: UIColor, highDark: UIColor
    ) -> Color {
        Color(uiColor: UIColor { traits in
            let high = traits.accessibilityContrast == .high
            if traits.userInterfaceStyle == .dark {
                return high ? highDark : dark
            }
            return high ? highLight : light
        })
    }

    private static func rgb(_ r: CGFloat, _ g: CGFloat, _ b: CGFloat) -> UIColor {
        UIColor(red: r / 255, green: g / 255, blue: b / 255, alpha: 1)
    }

    private static func rgba(_ r: CGFloat, _ g: CGFloat, _ b: CGFloat, _ a: CGFloat) -> UIColor {
        UIColor(red: r / 255, green: g / 255, blue: b / 255, alpha: a)
    }
}

extension Font {
    /// Monospaced semantic font that follows Dynamic Type.
    static func themeMono(_ style: Font.TextStyle = .callout, weight: Font.Weight = .regular) -> Font {
        .system(style, design: .monospaced, weight: weight)
    }
}

@MainActor
enum Announce {
    /// VoiceOver announcement for state changes (errors, outcomes, new messages).
    static func say(_ message: String) {
        UIAccessibility.post(notification: .announcement, argument: message)
    }
}
