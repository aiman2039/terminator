import Foundation

/// The privacy cover shows for every scene phase except active, before the
/// App Switcher snapshot is taken.
enum PrivacyCoverPolicy {
    static func covers(active: Bool) -> Bool { !active }
}
