import Foundation

/// The privacy cover shows for every scene phase except active, before the
/// App Switcher snapshot is taken.
enum PrivacyCoverPolicy {
    static func covers(active: Bool) -> Bool { !active }
}

/// When the app is locked: from each background phase until a new Face ID
/// approval, so content still in memory never shows before it. An inactive
/// phase alone (the Face ID sheet, Control Center) never locks. Face ID is
/// asked once by itself per background phase; after a cancel only the user's
/// tap asks again.
struct AppLockState: Equatable {
    private(set) var locked = false
    private(set) var prompting = false
    private var askedByItself = false
    /// Bumped by every background phase, so an older prompt's result is dropped.
    private(set) var epoch = 0

    /// `paired`: some computer is paired; without one there is nothing to hide.
    mutating func enteredBackground(paired: Bool) {
        epoch &+= 1
        locked = locked || paired
        prompting = false
        askedByItself = false
    }

    /// Returns true when Face ID must be asked now. `approved`: another
    /// prompt (a notification tap's connect) already got the approval.
    mutating func becameActive(approved: Bool) -> Bool {
        if approved {
            locked = false
            prompting = false
        }
        guard locked, !prompting, !askedByItself else { return false }
        askedByItself = true
        prompting = true
        return true
    }

    /// The user tapped Unlock. Returns true when Face ID must be asked now.
    mutating func retry() -> Bool {
        guard locked, !prompting else { return false }
        prompting = true
        return true
    }

    /// Returns true when this result unlocked the app.
    mutating func finished(approved: Bool, epoch: Int) -> Bool {
        guard epoch == self.epoch, prompting else { return false }
        prompting = false
        guard approved else { return false }
        locked = false
        return true
    }
}
