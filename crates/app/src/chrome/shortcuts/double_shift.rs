//! Double Shift detection for `JetBrains` Search Everywhere.

/// Double Shift (`JetBrains` Search Everywhere): two Shift taps with no
/// other key between them, inside [`DoubleShift::WINDOW`].
#[derive(Debug, Default)]
pub struct DoubleShift {
    down: bool,
    dirty: bool,
    last_tap: Option<std::time::Instant>,
}

impl DoubleShift {
    pub const WINDOW: std::time::Duration = std::time::Duration::from_millis(400);

    /// Feed one frame: `shift` alone is held, `other` input arrived.
    /// Returns true on the second tap.
    pub fn update(&mut self, shift: bool, other: bool, now: std::time::Instant) -> bool {
        if other {
            self.dirty = true;
            self.last_tap = None;
        }
        if shift && !self.down {
            self.down = true;
            self.dirty = other;
            return false;
        }
        if shift || !self.down {
            return false;
        }
        self.down = false;
        if self.dirty {
            return false;
        }
        let second = self
            .last_tap
            .is_some_and(|last| now.saturating_duration_since(last) <= Self::WINDOW);
        self.last_tap = if second { None } else { Some(now) };
        second
    }
}
