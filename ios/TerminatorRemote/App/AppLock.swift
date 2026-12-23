import UIKit

/// Keeps the privacy cover up after a background phase until Face ID gives a
/// new approval (`AppLockState` holds the rules). Connections start only
/// after the unlock and reuse the same approval.
@MainActor
final class AppLock {
    static let shared = AppLock()
    private var state = AppLockState()
    private var active = false
    private var onUnlock: (() -> Void)?

    func enteredBackground(paired: Bool) {
        active = false
        state.enteredBackground(paired: paired)
        HostsModel.shared.tapsHeld = true
        PrivacyCover.shared.show()
    }

    func becameInactive() {
        active = false
        PrivacyCover.shared.show()
    }

    /// `onUnlock` runs now when the app is not locked, else after the approval.
    func becameActive(onUnlock: @escaping () -> Void) {
        active = true
        self.onUnlock = onUnlock
        let ask = state.becameActive(approved: DeviceUnlock.app.isApproved)
        if ask { prompt() }
        refresh()
    }

    private func retry() {
        guard state.retry() else { return }
        prompt()
        refresh()
    }

    private func prompt() {
        let epoch = state.epoch
        Task {
            var approved = false
            do {
                try await DeviceUnlock.app.approve(reason: "Unlock Terminator Remote")
                approved = true
            } catch {}
            _ = state.finished(approved: approved, epoch: epoch)
            refresh()
        }
    }

    /// The Face ID sheet makes the app inactive: the cover goes away only
    /// when the app is both unlocked and active.
    private func refresh() {
        guard active else { return }
        if state.locked {
            PrivacyCover.shared.showLocked(prompting: state.prompting) { [weak self] in self?.retry() }
            return
        }
        PrivacyCover.shared.hide()
        HostsModel.shared.tapsHeld = false
        let done = onUnlock
        onUnlock = nil
        done?()
    }
}
