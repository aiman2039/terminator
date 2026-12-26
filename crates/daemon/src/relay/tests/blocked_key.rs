//! A permission key for a terminal that takes no input must not stall
//! hooks, other terminals, Revoke, a scope change or Stop.
#[cfg(unix)]
use super::permission::{Agent, answer_from_peer, shown};
use super::{Fixture, fixture};
use crate::relay::Command;
#[cfg(unix)]
use crate::relay::ops::SharedHost;
#[cfg(unix)]
use crate::remote_reply::tests::{Capture, runtime};
use crate::server::relock;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};
#[cfg(unix)]
use terminator_core::AgentState;
use terminator_core::remote_relay::{Control, Scope};
use terminator_relay_proto::LocalSigner;
#[cfg(unix)]
use terminator_relay_proto::app::{DaemonMessage, error_code};
use terminator_relay_proto::control::DeviceEntry;

const SOON: Duration = Duration::from_secs(3);

pub(super) fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < SOON, "{what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Gives session `s1` a real PTY whose program never reads, with a full
/// input buffer: the next blocking write waits until the program ends.
#[cfg(unix)]
struct StuckPty(Box<dyn portable_pty::Child + Send + Sync>);

#[cfg(unix)]
impl StuckPty {
    fn new(f: &Fixture) -> Self {
        use std::io::{Read, Write};
        let pair = portable_pty::native_pty_system()
            .openpty(portable_pty::PtySize::default())
            .unwrap();
        let mut command = portable_pty::CommandBuilder::new("/bin/sh");
        command.args(["-c", "stty raw -echo; printf R; exec sleep 60"]);
        let child = pair.slave.spawn_command(command).unwrap();
        drop(pair.slave);
        let mut reader = pair.master.try_clone_reader().unwrap();
        let mut ready = [0u8; 1];
        reader.read_exact(&mut ready).unwrap();
        assert_eq!(&ready, b"R");
        let fd = pair.master.as_raw_fd().unwrap();
        let mut writer = pair.master.take_writer().unwrap();
        let mut filled = 0u32;
        while terminator_sys::write_ready(fd) {
            writer.write_all(b"x").unwrap();
            filled = filled.saturating_add(1);
            assert!(filled < 4_000_000, "the PTY never fills");
        }
        let session = f.shared.runtime("s1").unwrap();
        let mut session = relock(&session);
        session.master = pair.master;
        session.writer = Arc::new(std::sync::Mutex::new(writer));
        drop(session);
        Self(child)
    }
}

#[cfg(unix)]
impl Drop for StuckPty {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[cfg(unix)]
#[test]
fn a_blocked_key_does_not_stall_the_next_hook_or_other_terminals() {
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    let mut claude = Agent::new(&f, "claude");
    claude.ask_permission("k1");
    let prompt = shown(&host).unwrap();
    let other = runtime(&Capture::default());
    relock(&f.shared.sessions).insert("s2".into(), Arc::clone(&other));
    let _stuck = StuckPty::new(&f);
    assert!(answer_from_peer(&f, &host, true, prompt, [7; 16]).ok);
    std::thread::sleep(Duration::from_millis(100));
    let event = claude.event(AgentState::Running, None);
    let shared = Arc::clone(&f.shared);
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let hook = shared.handle(terminator_core::Request::Hook(event)).is_ok();
        let typed = shared.forward_input(&other, b"a").is_ok();
        let _ = tx.send((hook, typed));
    });
    assert_eq!(
        rx.recv_timeout(SOON)
            .expect("a hook of the same session and other input must not wait for the PTY"),
        (true, true)
    );
}

#[cfg(unix)]
#[test]
fn a_blocked_key_answers_stale_and_the_prompt_stays_answerable_once() {
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    Agent::new(&f, "claude").ask_permission("k1");
    let prompt = shown(&host).unwrap();
    let stuck = StuckPty::new(&f);
    assert!(answer_from_peer(&f, &host, true, prompt.clone(), [7; 16]).ok);
    assert!(shown(&host).is_none(), "not answerable while the key waits");
    let mut answers = Vec::new();
    wait_until("the phone gets a final answer", || {
        answers.extend(relock(&f.shared.remote_relay.hub).take_out());
        !answers.is_empty()
    });
    let stale = answers.iter().any(|(_, bytes)| {
        matches!(
            DaemonMessage::decode(bytes),
            Ok(DaemonMessage::Response(r)) if r.id == 9 && r.error.as_deref() == Some(error_code::STALE)
        )
    });
    assert!(stale, "nothing was typed, so the answer is stale");
    assert_eq!(shown(&host), Some(prompt.clone()));
    drop(stuck);
    // A terminal that reads again takes one answer, once.
    let typed = Capture::default();
    relock(&f.shared.sessions).insert("s1".into(), runtime(&typed));
    assert!(answer_from_peer(&f, &host, true, prompt.clone(), [7; 16]).ok);
    wait_until("the key is typed", || !typed.0.lock().unwrap().is_empty());
    assert!(!answer_from_peer(&f, &host, true, prompt, [7; 16]).ok);
    assert_eq!(*typed.0.lock().unwrap(), b"1");
}

/// Runs `control` while a key write holds the device lock; `applied` must
/// hold before the lock is free.
fn applies_before_the_device_lock(
    f: &Fixture,
    (device, control): (&str, Control),
    applied: impl Fn() -> bool,
) {
    let held = f
        .shared
        .remote_relay
        .lock_device_authorization(device)
        .unwrap();
    let shared = Arc::clone(&f.shared);
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(
            shared
                .remote_relay
                .control(control, &super::options())
                .is_ok(),
        );
    });
    wait_until("the change applies before the device lock is free", applied);
    assert!(
        rx.try_recv().is_err(),
        "the reply still waits for the key write in flight"
    );
    drop(held);
    assert!(rx.recv_timeout(SOON).expect("the request ends"));
}

#[test]
fn stop_scope_and_revoke_apply_before_a_key_write_ends() {
    let f = fixture();
    let service = &f.shared.remote_relay;
    let device = relock(&service.store)
        .add(
            DeviceEntry::new(&LocalSigner::generate().public_key_bytes(), "Phone").unwrap(),
            1,
            &[7; 32],
        )
        .unwrap();
    relock(&service.store)
        .set_scope(&device, Scope::Control)
        .unwrap();
    let stop = Control::StopRemote {
        device: Some(device.clone()),
    };
    applies_before_the_device_lock(&f, (&device, stop), || {
        service
            .take_commands()
            .iter()
            .any(|c| matches!(c, Command::Stop { .. }))
    });
    let scope = Control::SetScope {
        id: device.clone(),
        scope: Scope::Notices,
    };
    applies_before_the_device_lock(&f, (&device, scope), || {
        relock(&service.store).scope(&device) == Scope::Notices
    });
    let revoke = Control::Revoke { id: device.clone() };
    applies_before_the_device_lock(&f, (&device, revoke), || {
        relock(&service.store).find(&device).is_none()
    });
}
