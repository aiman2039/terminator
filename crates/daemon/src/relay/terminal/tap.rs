//! The phone output tap. The PTY reader appends each output chunk under
//! a short `try_lock` and never waits: when the buffer is full or the lock
//! stays busy, the tap drops what it holds and marks an overflow, and the
//! relay worker sends a resync snapshot. It is never a channel and never a
//! subscriber, so a slow phone cannot slow the PTY reader.
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

/// Bytes a tap holds before it drops them and asks for a resync.
pub(crate) const TAP_BYTES: usize = 1024 * 1024;
/// `try_lock` attempts before a chunk counts as dropped.
const TRIES: usize = 64;

#[derive(Default)]
struct Pending {
    bytes: Vec<u8>,
    since: Option<Instant>,
}

/// What the worker took from a tap.
pub(crate) struct Taken {
    pub bytes: Vec<u8>,
    /// When the oldest byte arrived.
    pub since: Option<Instant>,
    /// Output was dropped: send a snapshot.
    pub overflow: bool,
}

#[derive(Default)]
pub(crate) struct Tap {
    pending: Mutex<Pending>,
    overflow: AtomicBool,
}

impl Tap {
    /// Called by the PTY reader with the runtime lock held. Never blocks.
    pub(crate) fn push(&self, data: &[u8]) {
        for _ in 0..TRIES {
            match self.pending.try_lock() {
                Ok(mut pending) => {
                    if pending.bytes.len().saturating_add(data.len()) > TAP_BYTES {
                        pending.bytes = Vec::new();
                        pending.since = None;
                        self.overflow.store(true, Ordering::Release);
                    } else {
                        pending.bytes.extend_from_slice(data);
                        pending.since.get_or_insert_with(Instant::now);
                    }
                    return;
                }
                Err(std::sync::TryLockError::Poisoned(_)) => break,
                Err(std::sync::TryLockError::WouldBlock) => std::hint::spin_loop(),
            }
        }
        self.overflow.store(true, Ordering::Release);
    }

    /// Takes everything; the lock is held only for the swap.
    pub(crate) fn take(&self) -> Taken {
        let (bytes, since) = match self.pending.lock() {
            Ok(mut pending) => (std::mem::take(&mut pending.bytes), pending.since.take()),
            Err(_) => (Vec::new(), None),
        };
        Taken {
            bytes,
            since,
            overflow: self.overflow.swap(false, Ordering::AcqRel),
        }
    }

    /// Bytes waiting, and when the oldest came.
    pub(crate) fn waiting(&self) -> (usize, Option<Instant>) {
        self.pending
            .try_lock()
            .map(|p| (p.bytes.len(), p.since))
            .unwrap_or((0, None))
    }

    pub(crate) fn overflowed(&self) -> bool {
        self.overflow.load(Ordering::Acquire)
    }

    /// Drops what is waiting (a snapshot replaces it).
    pub(crate) fn clear(&self) {
        let _ = self.take();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_tap_drops_its_bytes_and_asks_for_a_resync() {
        let tap = Tap::default();
        tap.push(&vec![b'a'; TAP_BYTES]);
        assert!(!tap.overflowed());
        tap.push(b"b");
        let taken = tap.take();
        assert!(taken.overflow);
        assert_eq!(taken.bytes.len(), 0);
        tap.push(b"c");
        let taken = tap.take();
        assert_eq!((taken.bytes.as_slice(), taken.overflow), (&b"c"[..], false));
    }

    #[test]
    fn a_busy_tap_never_blocks_the_writer() {
        let tap = std::sync::Arc::new(Tap::default());
        let held = tap.pending.lock().unwrap();
        let writer = {
            let tap = std::sync::Arc::clone(&tap);
            std::thread::spawn(move || tap.push(b"x"))
        };
        writer.join().unwrap();
        drop(held);
        assert!(tap.take().overflow, "dropped, not waited for");
    }
}
