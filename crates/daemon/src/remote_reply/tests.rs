use super::pairing::{Limiter, Pairing, Refused};
use super::*;
use std::{
    io::{Read, Write},
    net::TcpStream,
    sync::Mutex,
};
use terminator_core::*;

/// Bytes the fixture terminal received.
#[derive(Clone, Default)]
pub(crate) struct Capture(pub(crate) Arc<Mutex<Vec<u8>>>);
impl Write for Capture {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

struct Fixture {
    _dir: tempfile::TempDir,
    shared: Arc<Shared>,
    typed: Capture,
    port: u16,
    _server: Server,
}

/// A daemon with one live session whose Codex agent waits for input,
/// and the phone page served on an ephemeral loopback port.
fn fixture(include_text: bool) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths::at(dir.path().join("data"));
    paths.init().unwrap();
    let helper =
        crate::helper::Helper::stage(&crate::helper::fixture_source(), &paths.data).unwrap();
    let (store, mut state) = crate::storage::Store::open(&paths).unwrap();
    seed(&mut state, include_text);
    let shared = crate::startup::start_shared(crate::startup::StartInput {
        helper,
        catalog_paths: None,
        store,
        state,
        paths,
        auth: "fixture".into(),
    })
    .shared;
    let typed = Capture::default();
    relock(&shared.sessions).insert("s1".into(), runtime(&typed));
    let (server, addr) = Server::start(Arc::downgrade(&shared), 0).unwrap();
    Fixture {
        _dir: dir,
        shared,
        typed,
        port: addr.port(),
        _server: server,
    }
}

pub(crate) fn seed(state: &mut State, include_text: bool) {
    state.settings.remote_reply.enabled = true;
    state.settings.remote_reply.include_text = include_text;
    state.projects.push(Project {
        id: "p1".into(),
        name: "proj".into(),
        path: "/tmp".into(),
        layout: serde_json::Value::Null,
    });
    state.sessions.push(Session {
        review: false,
        remote: None,
        id: "s1".into(),
        project_id: "p1".into(),
        label: "shell".into(),
        cwd: "/tmp".into(),
        kind: SessionKind::Shell,
        file: None,
        lifecycle: Lifecycle::Running,
        created: 1,
        exit_code: None,
        rows: 24,
        cols: 80,
        generation: state.generation.clone(),
        pid: None,
        truncated: false,
        cwd_confirmed: false,
    });
    state.agents.push(Agent {
        invocation_id: "a1".into(),
        session_id: "s1".into(),
        kind: "codex".into(),
        provider_session_id: None,
        state: AgentState::WaitingInput,
        sequence: None,
        updated: 1,
        resume: None,
        process: None,
        parent_invocation_id: None,
        name: None,
    });
    state.notifications.push(Notification {
        id: "n1".into(),
        session_id: "s1".into(),
        invocation_id: "a1".into(),
        request_id: None,
        state: AgentState::WaitingInput,
        summary: "private question".into(),
        details: String::new(),
        created: 1,
        read: false,
        dismissed: false,
        resolved: false,
        snoozed_until: 0,
        prompt_key: None,
        turn_id: None,
        passive: false,
        uncertain: false,
    });
}

pub(crate) fn runtime(typed: &Capture) -> Arc<Mutex<crate::server::Runtime>> {
    let pair = portable_pty::native_pty_system()
        .openpty(portable_pty::PtySize::default())
        .unwrap();
    let mut parser =
        vt100::Parser::new_with_callbacks(24, 80, 100, crate::terminal_events::Events::default());
    parser.process(b"screen of the agent");
    let writer: Box<dyn Write + Send> = Box::new(typed.clone());
    Arc::new(Mutex::new(crate::server::Runtime {
        parser,
        master: pair.master,
        writer: Arc::new(Mutex::new(writer)),
        subscribers: vec![],
        token: String::new(),
        ended: false,
        exited: false,
        closing: false,
        inputs_in_flight: 0,
        shell_executable: None,
        commands: crate::commands::Commands::default(),
        osc_limit: Default::default(),
        last_input: 0,
        taps: Vec::new(),
    }))
}

/// One HTTP/1.1 request over loopback: `(status, body)`.
fn http(port: u16, (method, path): (&str, &str), headers: &[&str], body: &str) -> (u16, String) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let mut request = format!("{method} {path} HTTP/1.1\r\nConnection: close\r\n");
    for header in headers {
        request.push_str(&format!("{header}\r\n"));
    }
    if !body.is_empty() {
        request.push_str("Content-Type: application/json\r\n");
    }
    request.push_str(&format!("Content-Length: {}\r\n\r\n{body}", body.len()));
    stream.write_all(request.as_bytes()).unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    let status = response.get(9..12).unwrap().parse().unwrap();
    let body = response
        .split_once("\r\n\r\n")
        .map(|(_, body)| body.to_owned())
        .unwrap_or_default();
    (status, body)
}

impl Fixture {
    fn host(&self) -> String {
        format!("Host: 127.0.0.1:{}", self.port)
    }
    fn get(&self, path: &str, token: Option<&str>) -> (u16, String) {
        let auth = token.map(|t| format!("Authorization: Bearer {t}"));
        let mut headers = vec![self.host()];
        headers.extend(auth);
        let refs: Vec<&str> = headers.iter().map(String::as_str).collect();
        http(self.port, ("GET", path), &refs, "")
    }
    fn post(&self, path: &str, token: &str, body: &str) -> (u16, String) {
        let auth = format!("Authorization: Bearer {token}");
        http(self.port, ("POST", path), &[&self.host(), &auth], body)
    }
    /// Pairs through the page, the way a phone does.
    fn paired(&self) -> String {
        let Reply::Pairing { code, .. } = self.shared.remote_reply.control(Control::Pair).unwrap()
        else {
            panic!("expected a pairing code");
        };
        let body = format!(r#"{{"code":"{}","name":"phone"}}"#, code.expose());
        let (status, body) = http(self.port, ("POST", "/api/pair"), &[&self.host()], &body);
        assert_eq!(status, 200, "{body}");
        let json: serde_json::Value = serde_json::from_str(&body).unwrap();
        json["token"].as_str().unwrap().to_owned()
    }
    fn typed(&self) -> Vec<u8> {
        self.typed.0.lock().unwrap().clone()
    }
}

#[test]
fn the_listener_binds_loopback_only() {
    let (server, addr) = Server::start(Weak::new(), 0).unwrap();
    assert!(addr.ip().is_loopback(), "{addr}");
    assert_eq!(addr.ip(), std::net::IpAddr::from(Ipv4Addr::LOCALHOST));
    let _ = server.stop.send(());
}

#[test]
fn the_api_refuses_requests_without_a_paired_token() {
    let f = fixture(false);
    assert_eq!(f.get("/api/notices", None).0, 401);
    assert_eq!(f.get("/api/notices", Some("not-a-token")).0, 401);
    assert_eq!(f.post("/api/notices/n1/reply", "bad", "{}").0, 401);
    assert_eq!(f.typed().len(), 0);
    let token = f.paired();
    assert_eq!(f.get("/api/notices", Some(&token)).0, 200);
}

#[test]
fn an_unknown_host_header_is_refused() {
    let f = fixture(false);
    let (status, _) = http(f.port, ("GET", "/"), &["Host: attacker.example"], "");
    assert_eq!(status, 421);
    let (status, page) = f.get("/", None);
    assert_eq!(status, 200);
    assert!(page.contains("/app.js"));
}

#[test]
fn every_answer_carries_a_strict_content_security_policy() {
    let f = fixture(false);
    let mut stream = TcpStream::connect(("127.0.0.1", f.port)).unwrap();
    let request = format!(
        "GET / HTTP/1.1\r\n{}\r\nConnection: close\r\n\r\n",
        f.host()
    );
    stream.write_all(request.as_bytes()).unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    let response = response.to_ascii_lowercase();
    assert!(response.contains("content-security-policy: default-src 'none'; script-src 'self'"));
    assert!(response.contains("x-content-type-options: nosniff"));
    assert!(!response.contains("set-cookie"));
}

#[test]
fn notice_text_is_hidden_unless_the_user_opts_in() {
    let f = fixture(false);
    let token = f.paired();
    let (status, body) = f.get("/api/notices", Some(&token));
    assert_eq!(status, 200);
    assert!(body.contains("\"agent\":\"codex\""), "{body}");
    assert!(body.contains("\"replyable\":true"), "{body}");
    assert!(!body.contains("private question"), "{body}");
    assert!(!body.contains("project_id"), "{body}");
    let f = fixture(true);
    let token = f.paired();
    assert!(
        f.get("/api/notices", Some(&token))
            .1
            .contains("private question")
    );
}

#[test]
fn passive_permission_alerts_are_not_replyable() {
    let f = fixture(false);
    let token = f.paired();
    {
        let mut state = relock(&f.shared.state);
        state.agents[0].state = AgentState::WaitingPermission;
        state.notifications[0].state = AgentState::WaitingPermission;
        state.notifications[0].passive = true;
    }
    let (status, body) = f.get("/api/notices", Some(&token));
    assert_eq!(status, 200);
    assert!(body.contains("\"replyable\":false"), "{body}");
    let permission = r#"{"text":"y","state":"waiting_permission"}"#;
    assert_eq!(f.post("/api/notices/n1/reply", &token, permission).0, 409);
    assert_eq!(f.typed().len(), 0);
}

#[test]
fn a_reply_is_typed_without_enter() {
    let f = fixture(false);
    let token = f.paired();
    let body = r#"{"text":"yes please\r\n\u001b[A","state":"waiting_input"}"#;
    assert_eq!(f.post("/api/notices/n1/reply", &token, body).0, 204);
    assert_eq!(f.typed(), b"yes please[A");
    assert!(!f.typed().contains(&b'\r') && !f.typed().contains(&b'\n'));
}

#[test]
fn a_stale_reply_is_refused_with_409_and_types_nothing() {
    let f = fixture(false);
    let token = f.paired();
    // The phone showed another state than the notice has now.
    let permission = r#"{"text":"y","state":"waiting_permission"}"#;
    assert_eq!(f.post("/api/notices/n1/reply", &token, permission).0, 409);
    // The agent moved on.
    relock(&f.shared.state).agents[0].state = AgentState::Running;
    let input = r#"{"text":"y","state":"waiting_input"}"#;
    assert_eq!(f.post("/api/notices/n1/reply", &token, input).0, 409);
    relock(&f.shared.state).agents[0].state = AgentState::WaitingInput;
    // The notice was dismissed.
    assert_eq!(f.post("/api/notices/n1/dismiss", &token, "").0, 204);
    assert!(relock(&f.shared.state).notifications[0].dismissed);
    assert_eq!(f.post("/api/notices/n1/reply", &token, input).0, 409);
    assert_eq!(f.typed().len(), 0);
}

#[test]
fn a_permission_notice_never_takes_a_text_reply() {
    let f = fixture(false);
    let token = f.paired();
    {
        let mut state = relock(&f.shared.state);
        state.notifications[0].state = AgentState::WaitingPermission;
        state.agents[0].state = AgentState::WaitingPermission;
    }
    let (status, body) = f.get("/api/notices", Some(&token));
    assert_eq!(status, 200);
    assert!(body.contains("\"replyable\":false"), "{body}");
    let reply = r#"{"text":"1","state":"waiting_permission"}"#;
    assert_eq!(f.post("/api/notices/n1/reply", &token, reply).0, 409);
    assert_eq!(f.typed().len(), 0);
}

#[test]
fn peek_is_refused_without_the_notice_text_switch() {
    let f = fixture(false);
    let token = f.paired();
    let (status, body) = f.get("/api/notices/n1/screen", Some(&token));
    assert_eq!(status, 403);
    assert!(!body.contains("screen of the agent"), "{body}");
    // The page hides its Peek button from this flag.
    let (status, list) = f.get("/api/notices", Some(&token));
    assert_eq!(status, 200);
    assert!(list.contains("\"include_text\":false"), "{list}");
    let (_, script) = f.get("/app.js", None);
    assert!(script.contains("peekButton.hidden = !canPeek"), "{script}");
}

#[test]
fn snooze_and_peek_work_only_on_listed_notices() {
    let f = fixture(true);
    let token = f.paired();
    let (status, body) = f.get("/api/notices/n1/screen", Some(&token));
    assert_eq!(status, 200);
    assert!(body.contains("screen of the agent"), "{body}");
    assert_eq!(f.get("/api/notices/other/screen", Some(&token)).0, 404);
    assert_eq!(f.post("/api/notices/n1/snooze", &token, "").0, 204);
    assert!(relock(&f.shared.state).notifications[0].snoozed_until > now());
    assert_eq!(f.post("/api/notices/other/snooze", &token, "").0, 404);
}

#[test]
fn a_pairing_code_works_once_and_expires_after_five_minutes() {
    let dir = tempfile::tempdir().unwrap();
    let mut pairing = Pairing::new(dir.path());
    let (code, expires) = pairing.new_code(1000).unwrap();
    assert_eq!(expires, 1300);
    assert!(pairing.pair(code.expose(), "phone", 1001).is_ok());
    assert_eq!(
        pairing.pair(code.expose(), "phone", 1002).err(),
        Some(Refused::Invalid),
        "single use"
    );
    let (code, _) = pairing.new_code(2000).unwrap();
    assert_eq!(
        pairing.pair(code.expose(), "phone", 2300).err(),
        Some(Refused::Invalid),
        "expired"
    );
}

#[test]
fn failed_pairings_lock_pairing_and_burn_the_code() {
    let dir = tempfile::tempdir().unwrap();
    let mut pairing = Pairing::new(dir.path());
    let (code, _) = pairing.new_code(1000).unwrap();
    for _ in 0..5 {
        assert_eq!(
            pairing.pair("WRONG000", "", 1001).err(),
            Some(Refused::Invalid)
        );
    }
    assert_eq!(
        pairing.pair(code.expose(), "", 1002).err(),
        Some(Refused::Locked)
    );
    // After the lockout the burned code still fails.
    assert_eq!(
        pairing.pair(code.expose(), "", 1400).err(),
        Some(Refused::Invalid)
    );
}

#[test]
fn unknown_tokens_lock_the_api_for_a_minute() {
    let mut limiter = Limiter::new(3, 60, 60);
    assert!(!limiter.fail(0));
    assert!(!limiter.fail(1));
    assert!(limiter.fail(2));
    assert!(limiter.locked(61));
    assert!(!limiter.locked(62));
}

#[test]
fn tokens_are_saved_only_as_hashes_in_a_private_file() {
    let dir = tempfile::tempdir().unwrap();
    let mut pairing = Pairing::new(dir.path());
    let (code, _) = pairing.new_code(1).unwrap();
    let token = pairing.pair(code.expose(), "phone", 2).unwrap();
    assert_eq!(token.expose().len(), 64, "256 bits as hex");
    let file = dir.path().join("remote-reply-devices.json");
    let saved = std::fs::read_to_string(&file).unwrap();
    assert!(!saved.contains(token.expose()));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    // A new daemon reads the same devices.
    let mut again = Pairing::new(dir.path());
    assert!(again.authenticate(token.expose(), 3).is_ok());
}

#[cfg(unix)]
#[test]
fn device_file_refuses_a_symlink_and_tightens_permissions() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let dir = tempfile::tempdir().unwrap();
    let mut pairing = Pairing::new(dir.path());
    let (code, _) = pairing.new_code(1).unwrap();
    let token = pairing.pair(code.expose(), "phone", 2).unwrap();
    let file = dir.path().join("remote-reply-devices.json");
    let real = dir.path().join("real-devices.json");
    std::fs::rename(&file, &real).unwrap();
    symlink(&real, &file).unwrap();
    let mut linked = Pairing::new(dir.path());
    assert_eq!(
        linked.authenticate(token.expose(), 3).err(),
        Some(Refused::Invalid),
        "symlink device file grants no device"
    );
    std::fs::remove_file(&file).unwrap();
    std::fs::rename(&real, &file).unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
    let mut reopened = Pairing::new(dir.path());
    assert!(reopened.authenticate(token.expose(), 4).is_ok());
    let mode = std::fs::metadata(&file).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn every_device_hash_is_compared_and_revoke_stops_a_token() {
    let dir = tempfile::tempdir().unwrap();
    let mut pairing = Pairing::new(dir.path());
    let mut tokens = Vec::new();
    for now in [1, 2] {
        let (code, _) = pairing.new_code(now).unwrap();
        tokens.push(pairing.pair(code.expose(), "phone", now).unwrap());
    }
    let first = pairing.authenticate(tokens[0].expose(), 3).unwrap();
    let second = pairing.authenticate(tokens[1].expose(), 3).unwrap();
    assert_ne!(first, second);
    assert_eq!(pairing.devices().len(), 2);
    pairing.revoke(&first).unwrap();
    assert_eq!(
        pairing.authenticate(tokens[0].expose(), 4).err(),
        Some(Refused::Invalid)
    );
    assert!(pairing.authenticate(tokens[1].expose(), 4).is_ok());
}

#[test]
fn a_revoke_in_another_generation_reloads_the_device_cache() {
    let dir = tempfile::tempdir().unwrap();
    let mut first = Pairing::new(dir.path());
    let mut second = Pairing::new(dir.path());
    let (code, _) = first.new_code(1).unwrap();
    let token = first.pair(code.expose(), "phone", 2).unwrap();
    assert!(second.authenticate(token.expose(), 3).is_ok());
    let id = first.authenticate(token.expose(), 4).unwrap();
    first.revoke(&id).unwrap();
    assert_eq!(
        second.authenticate(token.expose(), 5).err(),
        Some(Refused::Invalid)
    );
}

#[test]
fn concurrent_pairing_writes_keep_every_device() {
    let dir = tempfile::tempdir().unwrap();
    let barrier = Arc::new(std::sync::Barrier::new(4));
    let mut threads = Vec::new();
    for n in 0..4 {
        let path = dir.path().to_path_buf();
        let barrier = Arc::clone(&barrier);
        threads.push(std::thread::spawn(move || {
            let mut pairing = Pairing::new(&path);
            let (code, _) = pairing.new_code(100 + n).unwrap();
            barrier.wait();
            pairing
                .pair(code.expose(), &format!("phone{n}"), 200 + n)
                .unwrap();
        }));
    }
    for thread in threads {
        thread.join().unwrap();
    }
    let mut check = Pairing::new(dir.path());
    assert_eq!(check.devices().len(), 4);
}

#[test]
fn device_cache_reloads_on_content_change_with_the_same_stamp() {
    let dir = tempfile::tempdir().unwrap();
    let mut pairing = Pairing::new(dir.path());
    let (code, _) = pairing.new_code(1).unwrap();
    let token = pairing.pair(code.expose(), "phone", 2).unwrap();
    assert!(pairing.authenticate(token.expose(), 3).is_ok());
    let file = dir.path().join("remote-reply-devices.json");
    let modified = std::fs::metadata(&file).unwrap().modified().unwrap();
    let len = usize::try_from(std::fs::metadata(&file).unwrap().len()).unwrap();
    std::fs::write(&file, vec![b' '; len]).unwrap();
    let file = std::fs::OpenOptions::new().write(true).open(&file).unwrap();
    file.set_times(std::fs::FileTimes::new().set_modified(modified))
        .unwrap();
    assert_eq!(
        pairing.authenticate(token.expose(), 4).err(),
        Some(Refused::Invalid)
    );
}

#[test]
fn no_token_or_code_reaches_logs_or_debug_output() {
    let dir = tempfile::tempdir().unwrap();
    let service = Service::new(dir.path());
    let reply = service.control(Control::Pair).unwrap();
    let Reply::Pairing { code, .. } = &reply else {
        panic!("expected a pairing code");
    };
    assert!(!format!("{reply:?}").contains(code.expose()));
    let token = relock(&service.pairing)
        .pair(code.expose(), "phone", now())
        .unwrap();
    assert!(!format!("{token:?}").contains(token.expose()));
    let status = format!("{:?}", service.control(Control::Devices).unwrap());
    assert!(!status.contains(token.expose()) && !status.contains(code.expose()));
    // Every log line of the page is a fixed text without arguments.
    for source in [include_str!("http.rs"), include_str!("mod.rs")] {
        for line in source.lines().filter(|l| l.contains("Console::err(")) {
            assert!(!line.contains('{'), "{line}");
        }
    }
}

#[test]
fn loopback_notice_operations_have_budgets_and_audit_only_counts() {
    let f = fixture(true);
    let token = f.paired();
    let (status, body) = f.get("/api/notices/n1/screen", Some(&token));
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("screen of the agent"));
    let reply = r#"{"text":"secret-reply-text","state":"waiting_input"}"#;
    assert_eq!(f.post("/api/notices/n1/reply", &token, reply).0, 204);
    let log = std::fs::read_to_string(f.shared.paths.data.join("relay-audit.log")).unwrap();
    assert!(log.contains("\"peek\"") && log.contains("\"reply\"") && log.contains("n1"));
    assert!(!log.contains("screen of the agent"), "{log}");
    assert!(!log.contains("secret-reply-text"), "{log}");
    for _ in 0..12 {
        assert_eq!(f.get("/api/notices", Some(&token)).0, 200);
    }
    assert_eq!(f.get("/api/notices", Some(&token)).0, 429);
}

#[test]
fn loopback_peek_refuses_an_encoded_response_over_the_cap() {
    let f = fixture(true);
    let token = f.paired();
    let runtime = f.shared.runtime("s1").unwrap();
    {
        let mut rt = relock(&runtime);
        rt.parser.screen_mut().set_size(200, 400);
        let row = format!("{}\r\n", "\"".repeat(400));
        for _ in 0..200 {
            rt.parser.process(row.as_bytes());
        }
    }
    let (status, body) = f.get("/api/notices/n1/screen", Some(&token));
    assert_eq!(status, 413, "encoded peek over cap is refused");
    assert!(body.is_empty(), "no over-cap body is sent");
    let log = std::fs::read_to_string(f.shared.paths.data.join("relay-audit.log")).unwrap();
    let line = log
        .lines()
        .rev()
        .find(|line| line.contains("\"event\":\"peek\""))
        .expect("peek audit");
    let entry: serde_json::Value = serde_json::from_str(line).unwrap();
    let detail = entry["detail"].as_str().unwrap();
    assert_eq!(detail, "0 bytes too_large", "{detail}");
    assert!(!log.contains("\"\"\"\"\"\""), "screen text is not logged");
}

#[test]
fn loopback_peek_audits_the_actual_encoded_response_bytes() {
    let f = fixture(true);
    let token = f.paired();
    let runtime = f.shared.runtime("s1").unwrap();
    {
        let mut rt = relock(&runtime);
        let row = format!("{}\r\n", "\"".repeat(80));
        for _ in 0..24 {
            rt.parser.process(row.as_bytes());
        }
    }
    let (status, body) = f.get("/api/notices/n1/screen", Some(&token));
    assert_eq!(status, 200);
    let max = crate::relay::limits::NoticeOp::Peek.max_response();
    assert!(body.len() <= max, "encoded body fits the cap");
    let log = std::fs::read_to_string(f.shared.paths.data.join("relay-audit.log")).unwrap();
    let line = log
        .lines()
        .rev()
        .find(|line| line.contains("\"event\":\"peek\""))
        .expect("peek audit");
    let entry: serde_json::Value = serde_json::from_str(line).unwrap();
    assert_eq!(
        entry["detail"].as_str().unwrap(),
        format!("{} bytes ok", body.len()),
        "the encoded body size is charged and audited"
    );
}
