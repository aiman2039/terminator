import Foundation

/// The name the user gives a computer. It stays on this iPhone (never sent to
/// the computer or the relay) and is only a label: routing uses the room id.
enum ComputerName {
    static let maxLength = 40
    /// One character can hold many combining marks, so bytes are limited too.
    static let maxBytes = 160

    /// Control characters, invisible format and BiDi characters and line breaks.
    private static let removed: Set<Unicode.GeneralCategory> = [.control, .format, .lineSeparator, .paragraphSeparator]

    /// One trimmed line, or nil when nothing is left (the default name shows).
    static func clean(_ text: String) -> String? {
        var scalars = String.UnicodeScalarView()
        for scalar in text.unicodeScalars where !removed.contains(scalar.properties.generalCategory) {
            scalars.append(scalar)
        }
        var out = ""
        for character in String(scalars).trimmingCharacters(in: .whitespaces).prefix(maxLength) {
            guard out.utf8.count + String(character).utf8.count <= maxBytes else { break }
            out.append(character)
        }
        out = out.trimmingCharacters(in: .whitespaces)
        return out.isEmpty ? nil : out
    }
}

/// Names live beside the push secrets, in the keychain group shared with the
/// notification extension: it shows the name on alerts. This device only.
extension PushSecretsStore {
    static func nameAccount(_ roomId: String) -> String {
        "name." + roomId
    }
}
