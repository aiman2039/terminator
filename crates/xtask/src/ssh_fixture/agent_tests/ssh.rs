//! Remote agents over real OpenSSH against the Docker sshd fixture, behind
//! a ProxyJump and a ProxyCommand. An `ssh` wrapper gives OpenSSH a config
//! of its own, so nothing reads or writes the user's `~/.ssh`.
use super::super::{Fixture, MAIN, PW, unavailable};
use super::swarm::Swarm;
use super::*;
use terminator_core::{Lifecycle, quote, ssh::SshFailure, swarm::TaskState};

const JUMP: &str = "via-jump";
const COMMAND: &str = "via-command";
/// Its proxy is a fake `tsh` whose login expired.
const EXPIRED: &str = "via-tsh";

/// Files that change how the `ssh` wrapper behaves.
const NO_MASTER: &str = "no-master";
const LOSE_REPLY: &str = "lose-reply";

struct Hosts<'a> {
    fixture: &'a Fixture,
    dir: std::path::PathBuf,
}

impl Hosts<'_> {
    fn h(&self) -> &Harness {
        self.fixture.h()
    }

    fn call(&self, session: &str, action: Action) -> Result<Report, agent::CallError> {
        agent::request(&Paths::at(self.h().root.clone()), session, action)
    }

    /// `ssh-project` resolves only inside the Docker network, so a direct
    /// connection cannot make these hosts work.
    fn write(fixture: &Fixture) -> Result<Hosts<'_>> {
        let dir = fixture.temp.path().join("ssh");
        fs::create_dir(&dir)?;
        let config = dir.join("config");
        fs::write(
            &config,
            format!(
                "Host jump\n HostName 127.0.0.1\n Port {port}\n\
                 Host {JUMP} {COMMAND}\n HostName ssh-project\n Port 22\n\
                 Host {JUMP}\n ProxyJump jump\n\
                 Host {COMMAND}\n ProxyCommand /usr/bin/ssh -F {config} -W %h:%p jump\n\
                 Host {EXPIRED}\n ProxyCommand {tsh} proxy ssh %r@%h:%p\n\
                 Host *\n User developer\n IdentityFile {key}\n IdentitiesOnly yes\n \
                 UserKnownHostsFile {known}\n GlobalKnownHostsFile /dev/null\n",
                port = fixture.pw_port,
                config = config.display(),
                tsh = dir.join("tools/tsh").display(),
                key = fixture.keys().join("id_ed25519").display(),
                known = dir.join("known_hosts").display(),
            ),
        )?;
        let wrapper = dir.join("tools/ssh");
        fs::create_dir(dir.join("tools"))?;
        fs::write(
            &wrapper,
            format!(
                "#!/bin/sh\ncd {dir}\ncase \" $* \" in\n\
                 *' -oControlMaster=auto '*) if [ -e {NO_MASTER} ]; then echo 'mux refused' >&2; exit 255; fi ;;\n\
                 esac\ncase \" $* \" in\n\
                 *' -T '*) if [ -e {LOSE_REPLY} ]; then rm {LOSE_REPLY}\n\
                 /usr/bin/ssh -F config \"$@\" >/dev/null; echo 'Connection reset' >&2; exit 255; fi ;;\n\
                 esac\nexec /usr/bin/ssh -F config \"$@\"\n",
                dir = quote(&dir.display().to_string()),
            ),
        )?;
        let tsh = dir.join("tools/tsh");
        fs::write(
            &tsh,
            "#!/bin/sh\necho 'ERROR: fixture login expired' >&2\nexit 1\n",
        )?;
        for tool in [wrapper, tsh] {
            fs::set_permissions(tool, fs::Permissions::from_mode(0o700))?;
        }
        Ok(Hosts { fixture, dir })
    }

    /// The host keys of the jump host and, under its network name, of the
    /// host itself or of a wrong one.
    fn trust(&self, right: bool) -> Result<()> {
        let keys = fs::read_to_string(self.fixture.keys().join("known_hosts"))?;
        let mut lines = keys.lines();
        let (main, jump) = (
            lines.next().context("host key")?,
            lines.next().context("jump key")?,
        );
        let key = if right { main } else { jump };
        let (_, key) = key.split_once(' ').context("key fields")?;
        fs::write(
            self.dir.join("known_hosts"),
            format!("{jump}\nssh-project {key}\n"),
        )?;
        Ok(())
    }

    fn add(&self, host: &str) -> Result<String> {
        let ssh = SshOptions {
            host: host.into(),
            ..Default::default()
        };
        add(self.h(), &remote_project(host, ssh))
    }

    /// Ends the sshd process that holds this agent's terminal: both sides
    /// lose the connection, and the worker gets a real hangup.
    fn drop_terminal(&self, session: &str) -> Result<()> {
        let script = format!(
            "import os,signal\n\
             for pid in filter(str.isdigit, os.listdir('/proc')):\n\
             \x20try:\n\
             \x20 args = open(f'/proc/{{pid}}/cmdline').read().split('\\0')[:-1]\n\
             \x20 stat = open(f'/proc/{{pid}}/stat').read().rsplit(')', 1)[1].split()\n\
             \x20except OSError: continue\n\
             \x20if args[-2:] == ['{session}', 'ssh'] and stat[4] != '0':\n\
             \x20 os.kill(int(stat[1]), signal.SIGKILL); print('dropped')\n"
        );
        let out = self
            .fixture
            .exec(MAIN, &format!("python3 -I -c {}", quote(&script)))?;
        ensure!(out.trim() == "dropped", "No agent terminal: {out:?}");
        self.h().wait(
            |_| self.record(session).is_ok_and(|s| !s.lifecycle.live()),
            10,
        )?;
        let record = self.record(session)?;
        assert!(agent::connection_lost(&record), "{record:?}");
        Ok(())
    }

    fn record(&self, session: &str) -> Result<Session> {
        let Response::State(state) = rpc(self.h(), Request::Snapshot)? else {
            bail!("No state")
        };
        let mut sessions = state.sessions.into_iter();
        sessions
            .find(|s| s.id == session)
            .context("No session record")
    }

    /// How many times the fake agent of `target` got `prompt`.
    fn received(&self, target: &agent::Target, prompt: &str) -> Result<usize> {
        let path = quote(&format!("{}/received", target.folder));
        let text = self
            .fixture
            .exec(MAIN, &format!("cat {path} 2>/dev/null || true"))?;
        Ok(text.lines().filter(|line| *line == prompt).count())
    }

    fn poll_done(&self, target: &agent::Target, turn: &str) -> Result<Report> {
        let poll = || {
            self.call(
                &target.session,
                Action::Poll {
                    turn: turn.to_owned(),
                },
            )
        };
        self.h()
            .wait(|_| poll().is_ok_and(|r| r.phase == Phase::Done), 25)?;
        Ok(poll()?)
    }
}

fn run(target: &agent::Target, turn: &str, prompt: &str) -> Action {
    Action::Run {
        target: target.clone(),
        turn: turn.into(),
        prompt: prompt.into(),
    }
}

#[test]
#[ignore = "Requires Docker, OpenSSH and built workspace binaries"]
fn openssh_remote_agents_behind_proxies() -> Result<()> {
    if let Some(reason) = unavailable() {
        bail!("SSH fixture unavailable: {reason}");
    }
    let mut fixture = Fixture::start()?;
    let tools = fixture.temp.path().join("ssh/tools");
    let path = format!("{}:{}", tools.display(), std::env::var("PATH")?);
    let harness = fixture.harness.as_mut().context("daemon harness")?;
    harness.env.insert("PATH".into(), path);
    harness.restart()?;
    let hosts = Hosts::write(&fixture)?;
    let encoded = {
        use base64::{Engine, engine::general_purpose::STANDARD};
        STANDARD.encode(FIXTURE)
    };
    for name in ["codex", "claude"] {
        fixture.exec(
            MAIN,
            &format!(
                "echo {encoded} | base64 -d > /usr/local/bin/{name} && chmod 755 /usr/local/bin/{name}"
            ),
        )?;
    }
    let jump = hosts.add(JUMP)?;
    let command = hosts.add(COMMAND)?;
    shows_the_error_of_the_proxy(&hosts)?;
    refuses_a_wrong_host_key(&hosts, &jump)?;
    hosts.trust(true)?;
    let one = start(hosts.h(), jump.clone(), (Transport::Ssh, Provider::Codex))?;
    let two = start(hosts.h(), command, (Transport::Ssh, Provider::Claude))?;
    works_without_a_shared_master(&hosts, &two)?;
    flow_survives_a_drop(&hosts, one, two.clone())?;
    lost_replies_are_read_again(&hosts, &two)?;
    swarm_reads_each_turn_once(&hosts, &jump)?;
    let three = start(hosts.h(), jump, (Transport::Ssh, Provider::Codex))?;
    stop_ends_the_turn(&hosts, &three)?;
    fixture.cleanup()
}

/// The setup page shows this text as it is.
fn shows_the_error_of_the_proxy(hosts: &Hosts<'_>) -> Result<()> {
    let ssh = SshOptions {
        host: EXPIRED.into(),
        ..Default::default()
    };
    let error = super::super::probe(hosts.h(), &remote_project(EXPIRED, ssh)).unwrap_err();
    let error = error.to_string();
    assert!(error.contains("ERROR: fixture login expired"), "{error}");
    Ok(())
}

fn refuses_a_wrong_host_key(hosts: &Hosts<'_>, project: &str) -> Result<()> {
    hosts.trust(false)?;
    let ssh = SshOptions {
        host: JUMP.into(),
        ..Default::default()
    };
    let probe = super::super::probe(hosts.h(), &remote_project(JUMP, ssh));
    let failure = super::super::ssh_failure(probe)?;
    assert_eq!(failure, SshFailure::ChangedHostKey);
    let create = Request::CreateRemoteAgent(CreateRequest {
        project: project.into(),
        transport: Transport::Ssh,
        another: false,
    });
    let Response::Created(session) = rpc(hosts.h(), create)? else {
        bail!("No session")
    };
    hosts.h().wait(
        |_| {
            hosts
                .record(&session.id)
                .is_ok_and(|s| s.lifecycle == Lifecycle::Ended)
        },
        15,
    )?;
    let error = hosts.call(&session.id, Action::Check).unwrap_err();
    assert!(matches!(error, agent::CallError::Ended), "{error}");
    Ok(())
}

fn works_without_a_shared_master(hosts: &Hosts<'_>, target: &agent::Target) -> Result<()> {
    let marker = hosts.dir.join(NO_MASTER);
    fs::write(&marker, "")?;
    hosts.call(&target.session, Action::Preflight)?;
    // The read found the working connection; the work uses it at once.
    let turn = terminator_core::id();
    hosts.call(&target.session, run(target, &turn, "unshared"))?;
    hosts.poll_done(target, &turn)?;
    assert_eq!(hosts.received(target, "unshared")?, 1);
    fs::remove_file(marker)?;
    Ok(())
}

/// Both steps lose their terminal after the start; the flow still ends
/// with both results and each agent got its prompt once.
fn flow_survives_a_drop(hosts: &Hosts<'_>, one: agent::Target, two: agent::Target) -> Result<()> {
    let h = hosts.h();
    let bundle = hosts.dir.join("project.bundle");
    let encoded = hosts.fixture.exec(
        MAIN,
        "runuser -u developer -- git -C /workspace/project bundle create - HEAD | base64 -w0",
    )?;
    fs::write(&bundle, {
        use base64::{Engine, engine::general_purpose::STANDARD};
        STANDARD.decode(encoded.trim())?
    })?;
    let root = h.root.join("checkout");
    git(
        &h.root,
        &[
            "clone",
            "--quiet",
            &bundle.display().to_string(),
            "checkout",
        ],
    )?;
    let project = h.project("checkout")?;
    let single = "version = 1\nname = \"Drop\"\n[[step]]\nid = \"one\"\ncommand = \"codex --model gpt-test\"\nprompt = \"hold\"\n";
    fs::create_dir_all(root.join(flow::FLOW_DIR))?;
    fs::write(flow::files::path_of(&root, "demo")?, single)?;
    let assignments = Assignments {
        digest: flow::machines::digest(&flow::parse(single)?).map_err(anyhow::Error::msg)?,
        targets: [("one".into(), one.clone())].into(),
    };
    let exe = std::env::current_exe()?;
    let bin = exe.parent().unwrap().parent().unwrap();
    let mut runner = launch(h, bin, (id(&project), "drop"), &assignments)?;
    h.wait(|_| hosts.received(&one, "hold").is_ok_and(|n| n == 1), 30)?;
    hosts.drop_terminal(&one.session)?;
    let status = wait_child(&mut runner.0, Duration::from_secs(40))?;
    let state = flow::control::read_state(&h.root.join(flow::RUN_DIR).join("drop"))?;
    ensure!(status.success(), "{state:?}");
    let step = state.steps.get("one").context("missing step")?;
    assert_eq!(step.status, flow::StepStatus::Done);
    assert!(step.note.as_ref().unwrap().starts_with("codex result"));
    assert_eq!(hosts.received(&one, "hold")?, 1);
    // The lost session takes no new work.
    for action in [
        Action::Check,
        Action::Preflight,
        run(&one, &terminator_core::id(), "late"),
    ] {
        let error = hosts.call(&one.session, action).unwrap_err();
        assert!(matches!(error, agent::CallError::Ended), "{error}");
    }
    assert_eq!(hosts.received(&one, "late")?, 0);
    // The other agent keeps its own connection.
    hosts.call(&two.session, Action::Preflight)?;
    Ok(())
}

/// The worker takes the prompt, and then the reply, the terminal and the
/// first result are lost. Only reads of the same turn follow.
fn lost_replies_are_read_again(hosts: &Hosts<'_>, target: &agent::Target) -> Result<()> {
    let lose = hosts.dir.join(LOSE_REPLY);
    let turn = terminator_core::id();
    fs::write(&lose, "")?;
    let error = hosts
        .call(&target.session, run(target, &turn, "hold"))
        .unwrap_err();
    assert!(matches!(error, agent::CallError::Uncertain(_)), "{error}");
    assert!(error.to_string().contains("Connection reset"), "{error}");
    assert!(!lose.exists());
    hosts.drop_terminal(&target.session)?;
    let done = hosts.poll_done(target, &turn)?;
    assert_eq!(
        (done.turn, done.result),
        (turn.clone(), "claude result".into())
    );
    fs::write(&lose, "")?;
    let again = hosts.call(&target.session, Action::Poll { turn });
    assert!(again.is_err(), "the reply was not lost");
    assert_eq!(hosts.received(target, "hold")?, 1);
    let unknown = hosts.call(
        &target.session,
        Action::Poll {
            turn: terminator_core::id(),
        },
    )?;
    assert_eq!(unknown.phase, Phase::Failed);
    // Closing the ended terminal releases it: no more reads.
    rpc(
        hosts.h(),
        Request::Remove {
            session: target.session.clone(),
        },
    )?;
    let error = hosts.call(&target.session, Action::Check).unwrap_err();
    assert!(matches!(error, agent::CallError::Ended), "{error}");
    Ok(())
}

/// Two agents of one host work at the same time. One loses its terminal,
/// the runner stops and resumes, and each task still arrives once. Without
/// an agent on that host, the next task waits for the owner.
fn swarm_reads_each_turn_once(hosts: &Hosts<'_>, jump: &str) -> Result<()> {
    let h = hosts.h();
    let kind = (Transport::Ssh, Provider::Codex);
    let one = start(h, jump.into(), kind)?;
    let two = start_agent(h, jump.into(), kind, true)?;
    assert_ne!((&one.session, &one.folder), (&two.session, &two.folder));
    let Response::State(state) = rpc(h, Request::Snapshot)? else {
        bail!("No state")
    };
    let checkout = h.root.join("checkout").canonicalize()?;
    let project = state
        .projects
        .iter()
        .find(|p| p.path == checkout)
        .context("no local checkout")?;
    let swarm = Swarm::start(h, &project.id, &[one.clone(), two.clone()])?;
    swarm.add("a", &["seed"])?;
    swarm.add("b", &["seed"])?;
    let mut runner = swarm.resume()?;
    h.wait(
        |_| {
            [&one, &two]
                .iter()
                .all(|t| hosts.received(t, "hold").is_ok_and(|n| n == 1))
        },
        40,
    )?;
    hosts.drop_terminal(&one.session)?;
    for key in ["a", "b"] {
        let note = swarm.wait(key, TaskState::Done)?.result_note;
        let note = note.context("no note")?;
        assert!(
            note.starts_with("codex result") && note.contains("Files on via-jump: folder "),
            "{note}"
        );
    }
    // Only the agent with a terminal takes more work.
    swarm.add("c", &["seed"])?;
    h.wait(|_| hosts.received(&two, "hold").is_ok_and(|n| n == 2), 30)?;
    swarm.stop(&mut runner)?;
    assert_eq!(swarm.task("c")?.state, TaskState::Claimed);
    let mut runner = swarm.resume()?;
    swarm.wait("c", TaskState::Done)?;
    assert_eq!(
        (hosts.received(&one, "hold")?, hosts.received(&two, "hold")?),
        (1, 2)
    );
    rpc(
        h,
        Request::Stop {
            session: two.session.clone(),
        },
    )?;
    swarm.add("d", &["seed"])?;
    let held = swarm.wait("d", TaskState::Blocked)?;
    let reason = held.block_reason.context("no reason")?;
    assert!(reason.contains("files on via-jump"), "{reason}");
    swarm.stop(&mut runner)
}

/// An explicit stop is not a lost connection: the worker, its agent and
/// its folder in `/tmp` go away.
fn stop_ends_the_turn(hosts: &Hosts<'_>, target: &agent::Target) -> Result<()> {
    let turn = terminator_core::id();
    hosts.call(&target.session, run(target, &turn, "hold"))?;
    hosts
        .h()
        .wait(|_| hosts.received(target, "hold").is_ok_and(|n| n == 1), 10)?;
    rpc(
        hosts.h(),
        Request::Stop {
            session: target.session.clone(),
        },
    )?;
    hosts
        .h()
        .wait(|_| hosts.record(&target.session).is_err(), 10)?;
    let left = hosts.fixture.exec(
        MAIN,
        &format!(
            "ls -d /tmp/terminator-agent-{} 2>/dev/null; grep -lsaE 'gpt[-]test' /proc/[0-9]*/cmdline || true",
            target.session
        ),
    )?;
    ensure!(left.trim().is_empty(), "Left on the host: {left}");
    // The jump host carried the connections; the host saw no direct one.
    ensure!(
        hosts.fixture.connections(PW)? > 0,
        "The jump host was not used"
    );
    Ok(())
}
