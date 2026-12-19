use super::*;
#[cfg(unix)]
fn shell(script: &str) -> Command {
    let mut c = Command::new("sh");
    c.args(["-c", script]);
    c
}
#[cfg(not(unix))]
fn shell(script: &str) -> Command {
    let mut c = Command::new("cmd");
    c.args(["/c", script]);
    c
}
#[cfg(unix)]
#[test]
fn background_process_holding_the_pipes_does_not_fail_a_finished_command() {
    let start = Instant::now();
    let output = run_command(
        shell("echo done; sleep 10 & exit 0"),
        CommandOptions {
            timeout: Duration::from_secs(5),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(output.stdout, b"done\n");
    assert!(start.elapsed() < Duration::from_secs(3));
}

#[cfg(unix)]
#[test]
fn timeout_still_applies_to_a_child_that_never_exits() {
    let start = Instant::now();
    assert!(
        run_command(
            shell("sleep 10"),
            CommandOptions {
                timeout: Duration::from_millis(80),
                ..Default::default()
            }
        )
        .unwrap_err()
        .to_string()
        .contains("timed out")
    );
    assert!(start.elapsed() < Duration::from_secs(2));
}

#[cfg(unix)]
#[test]
fn timed_out_command_gets_ctrl_c_to_clean_up_before_the_kill() {
    let dir = tempfile::tempdir().unwrap();
    let cleaned = dir.path().join("cleaned");
    let script = format!(
        "trap 'echo yes > {}; exit 130' INT; sleep 10 & wait",
        cleaned.display()
    );
    let error = run_command(
        shell(&script),
        CommandOptions {
            timeout: Duration::from_millis(200),
            ..Default::default()
        },
    )
    .unwrap_err();
    assert!(error.to_string().contains("timed out"), "{error}");
    assert_eq!(std::fs::read_to_string(&cleaned).unwrap(), "yes\n");
}
/// A child that never reads stdin must not wedge the caller in a blocking
/// write: the timeout clock starts before stdin is touched.
#[cfg(not(unix))]
fn sleeper(seconds: u32) -> Command {
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    let powershell =
        std::path::PathBuf::from(root).join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let mut command = Command::new(powershell);
    command.args([
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        &format!("Start-Sleep -Seconds {seconds}"),
    ]);
    command
}

#[cfg(windows)]
#[test]
fn blocked_stdin_still_times_out() {
    let start = Instant::now();
    let error = run_command(
        sleeper(30),
        CommandOptions {
            timeout: Duration::from_secs(3),
            input: Some(vec![b'x'; 4 * 1024 * 1024]),
            ..Default::default()
        },
    )
    .unwrap_err()
    .to_string();
    assert!(error.contains("timed out"), "{error}");
    assert!(start.elapsed() < Duration::from_secs(20));
}

#[cfg(unix)]
#[test]
fn overflow_is_explicit_for_both_streams() {
    for script in ["yes x", "yes x >&2"] {
        assert!(
            run_command(
                shell(script),
                CommandOptions {
                    stdout_limit: 100,
                    stderr_limit: 100,
                    ..Default::default()
                }
            )
            .unwrap_err()
            .to_string()
            .contains("exceeds")
        );
    }
}
#[cfg(unix)]
#[test]
fn session_leader_pid_equals_session_id() {
    let dir = tempfile::tempdir().unwrap();
    let ready = dir.path().join("ready");
    let staging = dir.path().join("ready.tmp");
    let mut command = Command::new("sh");
    command.arg("-c").arg(format!(
        "echo $$ > {staging} && mv {staging} {ready}; exec sleep 8",
        staging = staging.display(),
        ready = ready.display()
    ));
    let mut child = spawn_session_leader(command).unwrap();
    assert!(child.wait().unwrap().success());
    let start = Instant::now();
    let pid = loop {
        assert!(start.elapsed() < Duration::from_secs(3));
        if let Ok(contents) = std::fs::read_to_string(&ready)
            && let Ok(pid) = contents.trim().parse::<i32>()
        {
            break pid;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let tracked = rustix::process::Pid::from_raw(pid).unwrap();
    let sid = rustix::process::getsid(Some(tracked)).unwrap();
    assert_eq!(sid.as_raw_pid(), pid);
    crate::signals::signal_process(
        u32::try_from(pid).unwrap(),
        crate::signals::ProcSignal::Kill,
    )
    .unwrap();
}

#[cfg(unix)]
#[test]
fn stdin_and_accepted_exit_codes() {
    let o = run_command(
        shell("cat; exit 1"),
        CommandOptions {
            input: Some(b"hello".to_vec()),
            accepted_exit_codes: Some(vec![0, 1]),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(o.stdout, b"hello");
}

#[cfg(not(unix))]
#[test]
fn timeout_kills_a_sleeping_child() {
    let start = Instant::now();
    assert!(
        run_command(
            sleeper(10),
            CommandOptions {
                timeout: Duration::from_millis(300),
                ..Default::default()
            }
        )
        .unwrap_err()
        .to_string()
        .contains("timed out")
    );
    assert!(start.elapsed() < Duration::from_secs(10));
}

#[cfg(not(unix))]
#[test]
fn echo_returns_its_output() {
    let o = run_command(
        shell("echo hello"),
        CommandOptions {
            ..Default::default()
        },
    )
    .unwrap();
    assert!(String::from_utf8_lossy(&o.stdout).contains("hello"));
}
