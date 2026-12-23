//! The installer cannot start until the GUI has saved its buffers and layout.
use std::sync::{Condvar, Mutex};
use std::time::Duration;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum State {
    #[default]
    Idle,
    Requested,
    Approved,
    Cancelled,
}

#[derive(Default)]
pub(super) struct Checkpoint {
    state: Mutex<State>,
    changed: Condvar,
}

impl Checkpoint {
    /// Called only on WinSparkle's worker, never on the GUI thread.
    pub fn wait(&self, wake: impl FnOnce(), timeout: Duration) -> bool {
        let Ok(mut state) = self.state.lock() else {
            return false;
        };
        if *state == State::Requested {
            return false;
        }
        *state = State::Requested;
        wake();
        let Ok((mut state, _)) = self
            .changed
            .wait_timeout_while(state, timeout, |state| *state == State::Requested)
        else {
            return false;
        };
        let approved = *state == State::Approved;
        if !approved {
            *state = State::Idle;
        }
        approved
    }

    pub fn requested(&self) -> bool {
        self.state
            .lock()
            .is_ok_and(|state| *state == State::Requested)
    }

    pub fn approved(&self) -> bool {
        self.state
            .lock()
            .is_ok_and(|state| *state == State::Approved)
    }

    /// Returns false for an ordinary window close.
    pub fn approve(&self) -> bool {
        let Ok(mut state) = self.state.lock() else {
            return false;
        };
        if *state != State::Requested {
            return false;
        }
        *state = State::Approved;
        self.changed.notify_all();
        true
    }

    pub fn cancel(&self) {
        if let Ok(mut state) = self.state.lock() {
            *state = State::Cancelled;
            self.changed.notify_all();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, mpsc};

    #[test]
    fn installer_waits_for_checkpoint_and_cancel_refuses_it() {
        for approve in [true, false] {
            let checkpoint = Arc::new(Checkpoint::default());
            assert!(!checkpoint.approve());
            let worker = Arc::clone(&checkpoint);
            let (tx, rx) = mpsc::channel();
            let join = std::thread::spawn(move || {
                worker.wait(|| tx.send(()).unwrap(), Duration::from_secs(5))
            });
            rx.recv_timeout(Duration::from_secs(5)).unwrap();
            assert!(checkpoint.requested());
            if approve {
                assert!(checkpoint.approve());
            } else {
                checkpoint.cancel();
            }
            assert_eq!(join.join().unwrap(), approve);
            assert_eq!(checkpoint.approved(), approve);
            assert!(!checkpoint.requested());
        }
    }

    #[test]
    fn timeout_never_authorizes_installation() {
        let checkpoint = Checkpoint::default();
        assert!(!checkpoint.wait(|| {}, Duration::ZERO));
        assert!(!checkpoint.requested());
        assert!(!checkpoint.approved());
    }
}
