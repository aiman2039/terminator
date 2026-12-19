use super::*;
use std::os::unix::fs::PermissionsExt;

fn script(dir: &std::path::Path, body: &str) -> String {
    let path = dir.join("dialer.sh");
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
    path.display().to_string()
}

fn settings<'a>(program: &'a str, host: &'a str, port: u16, timeout: Duration) -> Settings<'a> {
    Settings {
        program,
        host,
        port,
        timeout,
        managed: false,
    }
}

#[test]
fn connected_disarms_and_finishes_the_watchdog() {
    let dir = tempfile::tempdir().unwrap();
    let program = script(dir.path(), "printf 'ready\\n'; sleep 30");
    let mut io = spawn(settings(
        &program,
        "relay.corp.test",
        443,
        Duration::from_secs(30),
    ))
    .unwrap();
    let mut buf = [0u8; 16];
    io.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
    let read = io.read(&mut buf).unwrap();
    assert_eq!(buf.get(..read).unwrap(), b"ready\n");
    io.connected();
    let deadline = Instant::now().checked_add(Duration::from_secs(2)).unwrap();
    while !io.watchdog.as_ref().is_some_and(WorkerThread::finished) {
        assert!(Instant::now() < deadline, "watchdog did not exit on disarm");
        thread::sleep(Duration::from_millis(10));
    }
    let started = Instant::now();
    drop(io);
    assert!(started.elapsed() < REAP_TIMEOUT, "drop must be bounded");
}

#[test]
fn watchdog_timeout_kills_the_process_group() {
    let dir = tempfile::tempdir().unwrap();
    let pidfile = dir.path().join("pid");
    let program = script(
        dir.path(),
        &format!("sleep 30 & echo $! > '{}'; sleep 30", pidfile.display()),
    );
    let io = spawn(settings(
        &program,
        "relay.test",
        443,
        Duration::from_secs(2),
    ))
    .unwrap();
    let deadline = Instant::now().checked_add(Duration::from_secs(3)).unwrap();
    while !pidfile.exists() {
        assert!(Instant::now() < deadline, "helper did not start");
        thread::sleep(Duration::from_millis(10));
    }
    let pid: u32 = std::fs::read_to_string(&pidfile)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    while terminator_core::signals::process_alive(pid) {
        assert!(
            Instant::now() < deadline,
            "watchdog did not kill the helper"
        );
        thread::sleep(Duration::from_millis(20));
    }
    let started = Instant::now();
    drop(io);
    assert!(started.elapsed() < REAP_TIMEOUT, "drop must be bounded");
}

#[test]
fn drop_reaps_the_root_without_a_zombie() {
    let dir = tempfile::tempdir().unwrap();
    let pidfile = dir.path().join("root-pid");
    let program = script(
        dir.path(),
        &format!("echo $$ > '{}'; echo ready; sleep 30", pidfile.display()),
    );
    let mut io = spawn(settings(
        &program,
        "relay.test",
        443,
        Duration::from_secs(30),
    ))
    .unwrap();
    io.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
    let mut buf = [0u8; 16];
    let read = io.read(&mut buf).unwrap();
    assert_eq!(buf.get(..read).unwrap(), b"ready\n");
    let pid: u32 = std::fs::read_to_string(&pidfile)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let started = Instant::now();
    drop(io);
    assert!(started.elapsed() < Duration::from_secs(2), "drop hung");
    let deadline = Instant::now().checked_add(Duration::from_secs(2)).unwrap();
    while terminator_core::signals::process_alive(pid) {
        assert!(Instant::now() < deadline, "root helper was not reaped");
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn reaper_takes_the_child_even_when_another_owner_holds_the_arc() {
    let child = Command::new("/bin/sh")
        .arg("-c")
        .arg("sleep 30")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let pid = child.id();
    let holder = Arc::new(Mutex::new(Some(child)));
    let extra_owner = Arc::clone(&holder);
    wait_or_reap(holder, Duration::from_millis(10));
    assert!(
        extra_owner.lock().unwrap().is_none(),
        "reaper moves the child out even while another owner holds the Arc"
    );
    let deadline = Instant::now().checked_add(Duration::from_secs(2)).unwrap();
    while terminator_core::signals::process_alive(pid) {
        assert!(Instant::now() < deadline, "reaper did not reap the child");
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn drop_kills_the_whole_process_group_without_hanging() {
    let dir = tempfile::tempdir().unwrap();
    let pidfile = dir.path().join("child-pid");
    let program = script(
        dir.path(),
        &format!(
            "sleep 30 & echo $! > '{}'; echo ready; sleep 30",
            pidfile.display()
        ),
    );
    let mut io = spawn(settings(
        &program,
        "relay.test",
        443,
        Duration::from_secs(30),
    ))
    .unwrap();
    io.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
    let mut buf = [0u8; 16];
    let read = io.read(&mut buf).unwrap();
    assert_eq!(buf.get(..read).unwrap(), b"ready\n");
    let pid: u32 = std::fs::read_to_string(&pidfile)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let started = Instant::now();
    drop(io);
    assert!(started.elapsed() < Duration::from_secs(2), "drop hung");
    let deadline = Instant::now().checked_add(Duration::from_secs(2)).unwrap();
    while terminator_core::signals::process_alive(pid) {
        assert!(Instant::now() < deadline, "group member survived drop");
        thread::sleep(Duration::from_millis(20));
    }
}
