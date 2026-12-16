//! When to send waiting output: batch for cost, but echo a typed key at
//! once. Pure functions over times and sizes.
use std::time::{Duration, Instant};
use terminator_relay_proto::term::ACK_WINDOW;

/// Send when this much waits.
pub(super) const FLUSH_BYTES: usize = 16 * 1024;
/// Oldest byte age that sends while the phone types.
const ACTIVE: Duration = Duration::from_millis(50);
/// Oldest byte age that sends when the phone sent no key for [`IDLE_AFTER`].
const IDLE: Duration = Duration::from_millis(200);
const IDLE_AFTER: Duration = Duration::from_secs(2);
/// Output this soon after a key is its echo: send at once.
const ECHO: Duration = Duration::from_millis(100);

/// Whether waiting output should go now.
pub(super) fn due(
    now: Instant,
    (waiting, since): (usize, Option<Instant>),
    last_key: Option<Instant>,
) -> bool {
    if waiting == 0 {
        return false;
    }
    if waiting >= FLUSH_BYTES {
        return true;
    }
    let ago = |at: Instant| now.saturating_duration_since(at);
    if last_key.is_some_and(|key| ago(key) <= ECHO) {
        return true;
    }
    let typing = last_key.is_some_and(|key| ago(key) < IDLE_AFTER);
    let age = since.map_or(Duration::MAX, ago);
    age >= if typing { ACTIVE } else { IDLE }
}

/// Bytes the daemon may still send before the phone acknowledges.
pub(super) fn room(sent: u64, acked: u64) -> usize {
    let ahead = sent.saturating_sub(acked);
    usize::try_from(ACK_WINDOW.saturating_sub(ahead)).unwrap_or(usize::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(base: Instant, ms: u64) -> Instant {
        base.checked_add(Duration::from_millis(ms)).unwrap()
    }

    #[test]
    fn output_waits_to_batch_but_an_echo_goes_at_once() {
        let t = Instant::now();
        assert!(!due(at(t, 10), (0, Some(t)), None), "nothing waits");
        assert!(!due(at(t, 100), (10, Some(t)), None), "idle batches 200 ms");
        assert!(due(at(t, 200), (10, Some(t)), None));
        assert!(due(at(t, 1), (FLUSH_BYTES, Some(t)), None), "full batch");
        assert!(due(at(t, 1), (1, Some(t)), Some(t)), "echo of a key");
        assert!(
            !due(at(t, 140), (1, Some(at(t, 120))), Some(t)),
            "typing batches 50 ms"
        );
        assert!(due(at(t, 180), (1, Some(at(t, 120))), Some(t)));
    }

    #[test]
    fn the_window_closes_at_256_kib_ahead() {
        assert_eq!(room(0, 0), 256 * 1024);
        assert_eq!(room(300 * 1024, 0), 0);
        assert_eq!(room(10, 10), 256 * 1024);
    }
}
