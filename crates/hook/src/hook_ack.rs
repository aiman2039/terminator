//! A permission-prompt hook does not wait for the daemon's decision (the
//! agent shows its prompt only after the hook exits), but it must not close
//! its socket before the daemon takes the event: on macOS a queued Unix
//! socket connection whose client already closed can be dropped before
//! `accept`, and the event is lost with no error. So the hook waits for
//! the daemon's reply, at most [`ACK_WAIT`].
use std::time::Duration;
use terminator_core::{Response, read_frame, transport};

/// The longest a permission-prompt hook waits for the daemon's reply.
pub(crate) const ACK_WAIT: Duration = Duration::from_millis(250);

/// Waits for the daemon's reply (or EOF, or [`ACK_WAIT`]); the answer is
/// not used.
pub(crate) fn wait_for_ack(stream: &mut transport::Stream) {
    if stream.set_read_timeout(Some(ACK_WAIT)).is_ok() {
        let _ = read_frame::<Response>(stream);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;
    use terminator_core::write_frame;

    #[test]
    fn prompt_hook_stays_connected_until_the_daemon_answers() {
        let (mut client, mut server) = transport::pair().unwrap();
        let daemon = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(80));
            write_frame(&mut server, &Response::Ok).unwrap();
            server
        });
        let started = Instant::now();
        wait_for_ack(&mut client);
        assert!(started.elapsed() >= Duration::from_millis(70));
        drop(daemon.join().unwrap());
    }

    #[test]
    fn prompt_hook_wait_is_bounded_without_an_answer() {
        let (mut client, _server) = transport::pair().unwrap();
        let started = Instant::now();
        wait_for_ack(&mut client);
        let waited = started.elapsed();
        assert!(waited >= ACK_WAIT.saturating_sub(Duration::from_millis(20)));
        assert!(waited < Duration::from_secs(2));
    }
}
