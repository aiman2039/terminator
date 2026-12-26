use std::sync::Arc;
use std::thread;
use std::time::Duration;

use terminator_core::remote_apps::{
    ErrorKind, HostMessage, RemoteAppsStatus, WindowId, WindowRole,
    protocol::{FrameEncoding, Framed, PROTOCOL_VERSION, Rect},
    retry_delay_seconds,
};
use terminator_sys::{FrameRect, SharedFrameReader};

use super::runtime::Next;
use super::{Handle, Runtime, worker::classify, worker::watch_detach};

/// Applies a message the way the worker does: frames decoded first.
fn apply(r: &mut Runtime, framed: Framed<HostMessage>) -> bool {
    let rgba = super::pixels::decode_frame(&framed);
    r.apply(framed, rgba)
}

fn runtime(dir: &std::path::Path) -> Runtime {
    Runtime::new("s1".into(), "p1".into(), dir.to_path_buf())
}

fn hello(protocol: u32) -> Framed<HostMessage> {
    Framed::new(HostMessage::Hello {
        protocol,
        version: "0.200.0".into(),
        display: Some(":100".into()),
        wayland_display: "wprs-0".into(),
        capabilities: Vec::new(),
    })
}

fn ready() -> Framed<HostMessage> {
    Framed::new(HostMessage::Ready)
}

fn opened(id: u64) -> Framed<HostMessage> {
    Framed::new(HostMessage::WindowOpened {
        id: WindowId(id),
        role: WindowRole::Toplevel,
        title: "xclock".into(),
        app_id: String::new(),
    })
}

fn rect(x: i32, y: i32, width: u32, height: u32) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

/// A frame of a `size` window whose `damage` is all one BGRA color.
fn damaged(id: u64, size: (u32, u32), damage: Rect, bgra: [u8; 4]) -> Framed<HostMessage> {
    let count = damage.width.checked_mul(damage.height).unwrap();
    let pixels = bgra.repeat(usize::try_from(count).unwrap());
    Framed::with_payload(
        HostMessage::Frame {
            id: WindowId(id),
            width: size.0,
            height: size.1,
            damage: vec![damage],
            encoding: FrameEncoding::ZstdBgra,
        },
        zstd::bulk::compress(&pixels, 1).unwrap(),
    )
}

/// A whole-window frame.
fn frame(id: u64, width: u32, height: u32, bgra: [u8; 4]) -> Framed<HostMessage> {
    damaged(id, (width, height), rect(0, 0, width, height), bgra)
}

fn exited(r: &mut Runtime) -> Next {
    r.bridge_exited((ErrorKind::Other, "Connection reset".into()))
}

#[test]
fn hello_alone_is_connecting_and_ready_connects() {
    let dir = tempfile::tempdir().unwrap();
    let mut r = runtime(dir.path());
    assert!(apply(&mut r, hello(PROTOCOL_VERSION)));
    let state = r.snapshot(0);
    assert_eq!(state.status, RemoteAppsStatus::Connecting);
    assert_eq!(state.display.as_deref(), Some(":100"));
    apply(&mut r, ready());
    assert_eq!(r.snapshot(0).status, RemoteAppsStatus::Connected);
}

#[test]
fn newer_host_protocol_stops_the_bridge_and_fails_for_good() {
    let dir = tempfile::tempdir().unwrap();
    let mut r = runtime(dir.path());
    let (tx, _rx) = std::sync::mpsc::sync_channel(1);
    assert!(r.bridge_started(tx));
    apply(&mut r, hello(PROTOCOL_VERSION + 1));
    assert!(r.input().is_none());
    assert!(matches!(exited(&mut r), Next::Stop));
    let state = r.snapshot(0);
    assert_eq!(state.status, RemoteAppsStatus::Failed);
    assert_eq!(state.error_kind, Some(ErrorKind::VersionMismatch));
    assert!(
        state
            .error
            .unwrap()
            .contains("Update Terminator on this computer")
    );
}

#[test]
fn frame_lands_in_shared_memory_as_rgba_and_close_removes_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let mut r = runtime(dir.path());
    apply(&mut r, hello(PROTOCOL_VERSION));
    apply(&mut r, opened(1));
    assert!(apply(&mut r, frame(1, 2, 2, [10, 20, 30, 255])));
    let window = r.snapshot(0).windows.remove(0);
    assert_eq!((window.width, window.height), (2, 2));
    assert_eq!(window.regions.len(), 0);
    let path = window.shm.unwrap();
    let reader = SharedFrameReader::open(&path).unwrap();
    let full = FrameRect {
        x: 0,
        y: 0,
        width: 2,
        height: 2,
    };
    let pixels = reader.read(window.sequence, &[full]).unwrap();
    assert_eq!(pixels[0].1, [30, 20, 10, 255].repeat(4));

    apply(
        &mut r,
        Framed::new(HostMessage::WindowClosed { id: WindowId(1) }),
    );
    assert_eq!(r.snapshot(0).windows.len(), 0);
    assert!(!path.exists());
}

#[test]
fn damage_patches_the_window_and_is_reported_since_a_revision() {
    let dir = tempfile::tempdir().unwrap();
    let mut r = runtime(dir.path());
    apply(&mut r, opened(1));
    apply(&mut r, frame(1, 4, 4, [0, 0, 0, 255]));
    let since = r.snapshot(0).revision;
    apply(
        &mut r,
        damaged(1, (4, 4), rect(1, 1, 1, 1), [0, 0, 255, 255]),
    );
    apply(
        &mut r,
        damaged(1, (4, 4), rect(2, 2, 1, 1), [0, 0, 255, 255]),
    );
    let window = r.snapshot(since).windows.remove(0);
    assert_eq!(window.regions, [rect(1, 1, 2, 2)]);
    // A viewer with nothing gets the whole window.
    assert_eq!(r.snapshot(0).windows[0].regions.len(), 0);
    let reader = SharedFrameReader::open(window.shm.as_ref().unwrap()).unwrap();
    let full = FrameRect {
        x: 0,
        y: 0,
        width: 4,
        height: 4,
    };
    let pixels = reader.read(window.sequence, &[full]).unwrap().remove(0).1;
    let red = [255, 0, 0, 255];
    let black = [0, 0, 0, 255];
    let at = |x: usize, y: usize| pixels.get((y * 4 + x) * 4..(y * 4 + x) * 4 + 4).unwrap();
    assert_eq!(at(1, 1), red);
    assert_eq!(at(2, 2), red);
    assert_eq!(at(0, 0), black);
}

#[test]
fn resize_moves_the_window_to_a_new_file_and_needs_a_whole_frame() {
    let dir = tempfile::tempdir().unwrap();
    let mut r = runtime(dir.path());
    apply(&mut r, opened(1));
    apply(&mut r, frame(1, 2, 2, [0; 4]));
    let first = r.snapshot(0).windows[0].shm.clone().unwrap();
    assert!(!apply(&mut r, damaged(1, (4, 3), rect(0, 0, 1, 1), [0; 4])));
    let since = r.snapshot(0).revision;
    apply(&mut r, frame(1, 4, 3, [0; 4]));
    let window = &r.snapshot(since).windows[0];
    assert_eq!((window.width, window.height), (4, 3));
    assert_eq!(window.regions.len(), 0);
    assert_ne!(window.shm.as_ref(), Some(&first));
    assert!(!first.exists());
}

#[test]
fn corrupt_or_unknown_frames_change_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let mut r = runtime(dir.path());
    apply(&mut r, opened(1));
    let before = r.snapshot(0).revision;
    let mut bad = frame(1, 2, 2, [0; 4]);
    bad.payload = b"junk".to_vec();
    assert!(!apply(&mut r, bad));
    assert!(!apply(&mut r, frame(9, 2, 2, [0; 4])));
    assert!(!apply(&mut r, frame(1, 70_000, 1, [0; 4])));
    assert_eq!(r.snapshot(0).revision, before);
}

#[test]
fn bridge_error_wins_over_the_exit_reason() {
    let dir = tempfile::tempdir().unwrap();
    let mut r = runtime(dir.path());
    apply(&mut r, opened(1));
    apply(
        &mut r,
        Framed::new(HostMessage::Error {
            kind: ErrorKind::XwaylandMissing,
            message: "Xwayland not found".into(),
        }),
    );
    // Not shown before the bridge exits.
    assert_eq!(r.snapshot(0).error_kind, None);
    assert!(matches!(exited(&mut r), Next::Stop));
    let state = r.snapshot(0);
    assert_eq!(state.status, RemoteAppsStatus::Failed);
    assert_eq!(state.error_kind, Some(ErrorKind::XwaylandMissing));
    assert_eq!(state.windows.len(), 0);
}

#[test]
fn popups_are_listed_after_their_parents() {
    let dir = tempfile::tempdir().unwrap();
    let mut r = runtime(dir.path());
    apply(
        &mut r,
        Framed::new(HostMessage::WindowOpened {
            id: WindowId(1),
            role: WindowRole::Popup {
                parent: WindowId(2),
                x: 0,
                y: 0,
            },
            title: String::new(),
            app_id: String::new(),
        }),
    );
    apply(&mut r, opened(2));
    let ids: Vec<u64> = r.snapshot(0).windows.iter().map(|w| w.id.0).collect();
    assert_eq!(ids, [2, 1]);
}

#[test]
fn long_poll_wakes_on_change_and_times_out_without_one() {
    let dir = tempfile::tempdir().unwrap();
    let handle = Arc::new(Handle::new(runtime(dir.path())));
    let since = handle.snapshot().revision;
    assert!(
        handle
            .wait_newer(since, Duration::from_millis(20))
            .is_none()
    );
    let waker = Arc::clone(&handle);
    let poke = thread::spawn(move || {
        thread::sleep(Duration::from_millis(30));
        waker.update(|r| {
            apply(r, opened(1));
        });
    });
    let state = handle.wait_newer(since, Duration::from_secs(5)).unwrap();
    assert_eq!(state.windows.len(), 1);
    poke.join().unwrap();
}

#[test]
fn cursor_is_sent_once_as_rgba_with_a_new_serial_per_change() {
    use base64::Engine as _;
    let dir = tempfile::tempdir().unwrap();
    let mut r = runtime(dir.path());
    let cursor = |payload: Vec<u8>, name: Option<&str>| {
        Framed::with_payload(
            HostMessage::Cursor {
                width: u32::from(name.is_none()),
                height: u32::from(name.is_none()),
                hotspot_x: 3,
                hotspot_y: 4,
                name: name.map(str::to_owned),
            },
            payload,
        )
    };
    assert!(apply(&mut r, cursor(vec![1, 2, 3, 255], None)));
    let state = r.snapshot(0);
    let first = state.cursor.unwrap();
    let rgba = base64::engine::general_purpose::STANDARD
        .decode(&first.rgba)
        .unwrap();
    assert_eq!(rgba, [3, 2, 1, 255]);
    assert_eq!((first.hotspot_x, first.hotspot_y), (3, 4));
    assert!(r.snapshot(state.revision).cursor.is_none());
    apply(&mut r, cursor(Vec::new(), Some("text")));
    let second = r.snapshot(state.revision).cursor.unwrap();
    assert_eq!(second.name.as_deref(), Some("text"));
    assert!(second.serial > first.serial);
}

#[test]
fn copied_text_is_sent_once_with_a_new_serial_and_oversized_text_is_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let mut r = runtime(dir.path());
    let data = |bytes: Vec<u8>| {
        Framed::with_payload(
            HostMessage::ClipboardData {
                mime_type: "UTF8_STRING".into(),
            },
            bytes,
        )
    };
    assert!(apply(&mut r, data(b"one".to_vec())));
    let first = r.snapshot(0).clipboard.unwrap().serial;
    assert!(apply(&mut r, data(b"two".to_vec())));
    let state = r.snapshot(0);
    let clip = state.clipboard.unwrap();
    assert_eq!(clip.text, "two");
    assert!(clip.serial > first);
    assert!(r.snapshot(state.revision).clipboard.is_none());
    let huge = vec![b'x'; terminator_core::remote_apps::MAX_CLIPBOARD + 1];
    assert!(!apply(&mut r, data(huge)));
}

#[test]
fn exit_reasons_name_the_missing_bridge_and_a_stopped_wprsd() {
    let (kind, text) = classify(Some(127), b"sh: terminator-remote-bridge: not found\n");
    assert_eq!(kind, ErrorKind::WprsdMissing);
    assert!(text.contains("not installed on the host"));
    let (kind, text) = classify(Some(1), b"server disconnected: Err(..)\n");
    assert_eq!(kind, ErrorKind::WprsdStopped);
    assert!(text.contains("wprsd stopped"));
    let (kind, _) = classify(None, b"");
    assert_eq!(kind, ErrorKind::Other);
}

#[test]
fn retries_back_off_to_a_minute_and_skip_install_problems() {
    let delays: Vec<u64> = (1..=9).map(retry_delay_seconds).collect();
    assert_eq!(delays, [1, 2, 4, 8, 16, 32, 60, 60, 60]);
    assert!(ErrorKind::WprsdMissing.permanent());
    assert!(ErrorKind::VersionMismatch.permanent());
    assert!(ErrorKind::HostSetup.permanent());
    assert!(ErrorKind::TakenOver.permanent());
    assert!(!ErrorKind::WprsdStopped.permanent());
    assert!(!ErrorKind::Other.permanent());
}

#[test]
fn retry_keeps_the_error_and_only_ready_clears_it_and_the_backoff() {
    let dir = tempfile::tempdir().unwrap();
    let mut r = runtime(dir.path());
    apply(&mut r, hello(PROTOCOL_VERSION));
    apply(&mut r, ready());
    apply(&mut r, opened(1));
    apply(&mut r, frame(1, 1, 1, [0; 4]));
    assert!(matches!(exited(&mut r), Next::Retry(1)));
    let state = r.snapshot(0);
    assert_eq!(state.status, RemoteAppsStatus::Connecting);
    assert_eq!(state.error.as_deref(), Some("Connection reset"));
    assert_eq!((state.retry_attempt, state.retry_in_seconds), (1, 1));
    assert_eq!(state.windows.len(), 0);

    // A bridge that says hello and dies still backs off further.
    r.retry_started();
    apply(&mut r, hello(PROTOCOL_VERSION));
    assert!(matches!(exited(&mut r), Next::Retry(2)));

    r.retry_started();
    apply(&mut r, hello(PROTOCOL_VERSION));
    assert_eq!(r.snapshot(0).status, RemoteAppsStatus::Connecting);
    apply(&mut r, ready());
    let state = r.snapshot(0);
    assert_eq!(state.status, RemoteAppsStatus::Connected);
    assert_eq!((state.error, state.retry_attempt), (None, 0));
    assert!(matches!(exited(&mut r), Next::Retry(1)));
}

#[test]
fn stop_request_wakes_a_waiting_retry_and_ends_disconnected() {
    let dir = tempfile::tempdir().unwrap();
    let handle = Arc::new(Handle::new(runtime(dir.path())));
    let (tx, _rx) = std::sync::mpsc::sync_channel(1);
    assert!(handle.update(|r| r.bridge_started(tx)));
    assert!(!handle.wait_stop(Duration::from_millis(10)));
    let stopper = Arc::clone(&handle);
    let stop = thread::spawn(move || {
        thread::sleep(Duration::from_millis(30));
        stopper.request_stop();
    });
    assert!(handle.wait_stop(Duration::from_secs(5)));
    assert!(handle.read(|r| r.input().is_none()));
    stop.join().unwrap();
    let (tx, _rx) = std::sync::mpsc::sync_channel(1);
    assert!(!handle.update(|r| r.bridge_started(tx)));
    assert!(matches!(handle.update(exited), Next::Stop));
    assert_eq!(handle.snapshot().status, RemoteAppsStatus::Disconnected);
}

#[test]
fn detach_timeout_stops_a_session_nobody_views() {
    let dir = tempfile::tempdir().unwrap();
    let handle = Handle::new(runtime(dir.path()));
    let limit: super::worker::DetachLimit = Box::new(|| Some(Duration::from_millis(20)));
    watch_detach(&handle, &limit, Duration::from_millis(30));
    assert!(handle.read(|r| r.stop_requested));
}

#[test]
fn detach_timeout_of_never_keeps_the_session() {
    let dir = tempfile::tempdir().unwrap();
    let handle = Arc::new(Handle::new(runtime(dir.path())));
    let watched = Arc::clone(&handle);
    let watcher = thread::spawn(move || {
        let never: super::worker::DetachLimit = Box::new(|| None);
        watch_detach(&watched, &never, Duration::from_millis(10));
    });
    thread::sleep(Duration::from_millis(60));
    assert!(!handle.read(|r| r.stop_requested));
    // The watcher ends with the session.
    handle.update(|r| r.end(None));
    watcher.join().unwrap();
}

#[test]
fn a_stalled_bridge_drops_pointer_moves_and_refuses_other_input() {
    use terminator_core::remote_apps::ClientMessage;
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    let key = || {
        (
            ClientMessage::Key {
                id: WindowId(1),
                keycode: 30,
                pressed: true,
            },
            Vec::new(),
        )
    };
    let motion = || {
        (
            ClientMessage::PointerMotion {
                id: WindowId(1),
                x: 1.0,
                y: 2.0,
            },
            Vec::new(),
        )
    };
    super::runtime::enqueue(&tx, vec![key()]).unwrap();
    super::runtime::enqueue(&tx, vec![motion(), motion()]).unwrap();
    assert!(super::runtime::enqueue(&tx, vec![key()]).is_err());
    assert!(rx.try_recv().is_ok());
    assert!(
        rx.try_recv().is_err(),
        "the queue never grew past its bound"
    );
    drop(rx);
    assert!(super::runtime::enqueue(&tx, vec![key()]).is_err());
}

#[cfg(unix)]
#[test]
fn a_bridge_that_ignores_stop_is_killed_after_the_grace_time() {
    use std::sync::{Mutex, atomic::AtomicBool};
    let dir = tempfile::tempdir().unwrap();
    let handle = Handle::new(runtime(dir.path()));
    let child = Mutex::new(
        std::process::Command::new("sleep")
            .arg("30")
            .spawn()
            .unwrap(),
    );
    let done = AtomicBool::new(false);
    handle.request_stop();
    let started = std::time::Instant::now();
    super::worker::kill_after_stop(&handle, &child, &done, Duration::from_millis(100));
    let status = child.lock().unwrap().wait().unwrap();
    assert!(!status.success());
    assert!(started.elapsed() < Duration::from_secs(5));
}
