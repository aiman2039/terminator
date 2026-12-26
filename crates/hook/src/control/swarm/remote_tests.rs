//! The remote pool against a board and hosts that a test controls.
use super::{
    super::remote_turn::{Link, Reply},
    remote::{Board, Pool},
};
use anyhow::Result;
use std::{
    cell::RefCell,
    collections::VecDeque,
    path::PathBuf,
    rc::Rc,
    sync::mpsc::{self, Receiver},
};
use terminator_core::{
    Paths,
    remote::agent::{Action, CallError, Phase, Report, Target},
    swarm::{
        BoardConfig, BoardSnapshot, CHANNEL_WORK, ClaimRequest, CreateTask, Task, TaskState,
        UnblockInput, db, events,
        placement::{self, Placement, RemoteWorker},
        tasks, transitions,
    },
};

/// What the hosts do with each call, and every call that they got.
#[derive(Default)]
struct Hosts {
    sent: Vec<Action>,
    checked: Vec<String>,
    /// Answers to `Run` and `Poll` in order. Empty: the turn still runs.
    replies: VecDeque<Answer>,
    /// The answer of every check. `None`: ready.
    unready: Option<CallError>,
}

enum Answer {
    Error(CallError),
    Done(&'static str),
    Failed(&'static str),
    OtherTurn,
}

#[derive(Clone, Default)]
struct Fake(Rc<RefCell<Hosts>>);

impl Fake {
    fn answer(&self, answer: Answer) {
        self.0.borrow_mut().replies.push_back(answer);
    }

    fn prompts(&self) -> Vec<(String, String)> {
        let hosts = self.0.borrow();
        hosts
            .sent
            .iter()
            .filter_map(|action| match action {
                Action::Run { target, prompt, .. } => {
                    Some((target.session.clone(), prompt.clone()))
                }
                _ => None,
            })
            .collect()
    }
}

fn ready<T>(value: T) -> Receiver<T> {
    let (tx, rx) = mpsc::channel();
    tx.send(value).unwrap();
    rx
}

impl Link for Fake {
    fn send(&self, session: &str, action: Action) -> Result<Receiver<Reply>> {
        let turn = match &action {
            Action::Run { turn, .. } | Action::Poll { turn } => turn.clone(),
            other => panic!("{other:?}"),
        };
        let mut hosts = self.0.borrow_mut();
        hosts.sent.push(action);
        let target = target(session);
        let report = |phase, result: &str, error: &str| Report {
            session: session.into(),
            phase,
            provider: Some(target.provider),
            model: None,
            folder: target.folder.clone(),
            head: target.head.clone(),
            current_head: "abcdef1234567890".into(),
            dirty: Some(true),
            thread: target.thread.clone(),
            challenge: target.challenge.clone(),
            reply: format!("PONG {}", target.challenge),
            turn: turn.clone(),
            result: result.into(),
            error: error.into(),
        };
        Ok(ready(match hosts.replies.pop_front() {
            None => Ok(report(Phase::Running, "", "")),
            Some(Answer::Error(error)) => Err(error),
            Some(Answer::Done(text)) => Ok(report(Phase::Done, text, "")),
            Some(Answer::Failed(text)) => Ok(report(Phase::Failed, "", text)),
            Some(Answer::OtherTurn) => Ok(Report {
                turn: "other".into(),
                ..report(Phase::Done, "x", "")
            }),
        }))
    }

    fn preflight(&self, target: &Target) -> Result<Receiver<Result<(), CallError>>> {
        let mut hosts = self.0.borrow_mut();
        hosts.checked.push(target.session.clone());
        Ok(ready(hosts.unready.clone().map_or(Ok(()), Err)))
    }
}

fn target(session: &str) -> Target {
    serde_json::from_value(serde_json::json!({
        "session": session, "challenge": "c", "host": "build", "provider": "codex",
        "folder": format!("/work/{session}"), "head": "base", "thread": "t"
    }))
    .unwrap()
}

struct Fixture {
    _root: tempfile::TempDir,
    dir: PathBuf,
    config: BoardConfig,
    host: Fake,
    pool: Pool,
    number: u64,
}

impl Fixture {
    /// `agents`: session and saved host.
    fn new(agents: &[(&str, &str)]) -> Self {
        let root = tempfile::tempdir().unwrap();
        let paths = Paths::at(root.path().join("data"));
        let config = BoardConfig {
            id: "b".into(),
            name: "Board".into(),
            goal: "Goal".into(),
            project_id: "local".into(),
            project_path: root.path().into(),
            lead_command: None,
            worker_command: "codex".into(),
            reviewer_command: None,
            max_workers: 1,
            lease_secs: 30,
            auto_worktree: true,
            lead_session: None,
            created_at: 1,
            ended: false,
        };
        let dir = db::create_board(&paths.data, &config).unwrap();
        let workers: Vec<RemoteWorker> = agents
            .iter()
            .map(|(session, host)| RemoteWorker {
                project: format!("id-{host}"),
                name: (*host).into(),
                target: target(session),
            })
            .collect();
        placement::set_workers(&db::open_db(&dir).unwrap(), &workers).unwrap();
        let host = Fake::default();
        let pool = Pool::open(&dir, &config, Box::new(host.clone())).unwrap();
        Self {
            _root: root,
            dir,
            config,
            host,
            pool,
            number: 1,
        }
    }

    fn add(&self, key: &str, role: &str, needs: &[&str]) {
        let task = CreateTask {
            key: key.into(),
            channel: CHANNEL_WORK.into(),
            role: role.into(),
            brief: format!("Do {key}"),
            labels: Default::default(),
            needs: needs.iter().map(|need| (*need).to_owned()).collect(),
            created_by: "lead".into(),
        };
        tasks::create_task(&mut db::open_db(&self.dir).unwrap(), &task).unwrap();
    }

    fn tick(&mut self, times: usize) {
        let board = Board {
            dir: &self.dir,
            config: &self.config,
        };
        for _ in 0..times {
            self.pool.tick(&board, &mut self.number);
        }
    }

    /// Waits past the time between two polls of a turn.
    fn tick_after_poll_time(&mut self) {
        std::thread::sleep(std::time::Duration::from_millis(3100));
        self.tick(2);
    }

    /// The runner ends, and `swarm resume` opens the board again.
    fn restart(&mut self) {
        self.pool.leave(&Board {
            dir: &self.dir,
            config: &self.config,
        });
        self.pool = Pool::open(&self.dir, &self.config, Box::new(self.host.clone())).unwrap();
    }

    fn task(&self, key: &str) -> Task {
        tasks::get_task(&db::open_db(&self.dir).unwrap(), key).unwrap()
    }

    fn place(&self, key: &str) -> Placement {
        placement::read(&db::open_db(&self.dir).unwrap(), key).unwrap()
    }

    fn snapshot(&self) -> BoardSnapshot {
        events::snapshot(&self.dir).unwrap()
    }

    fn claim_here(&self) -> Option<Task> {
        let request = ClaimRequest {
            channel: CHANNEL_WORK.into(),
            role: None,
            actor: "worker-9".into(),
            lease_secs: 30,
            worktree_name: None,
            remote: None,
        };
        tasks::claim_next(&mut db::open_db(&self.dir).unwrap(), &request).unwrap()
    }

    fn unblock(&self, key: &str, actor: &str) -> bool {
        let input = UnblockInput {
            task_key: key,
            actor,
            answer: None,
            mark_done: false,
        };
        transitions::unblock_or_reopen(&mut db::open_db(&self.dir).unwrap(), &input).is_ok()
    }
}

#[test]
fn each_agent_takes_one_task_and_its_result_reaches_the_board() {
    let mut f = Fixture::new(&[("s1", "build"), ("s2", "build")]);
    for key in ["a", "b", "c"] {
        f.add(key, "worker", &[]);
    }
    f.host.answer(Answer::Done(
        "RESULT: DONE\nAll tests pass \x1b[31m\u{202e}ok",
    ));
    f.tick(2);
    let sessions: Vec<String> = f.host.prompts().into_iter().map(|p| p.0).collect();
    assert_eq!(sessions, ["s1", "s2"], "two agents, two tasks");
    assert_eq!(f.task("c").state, TaskState::Ready);
    f.tick(1);

    let done = f.task("a");
    assert_eq!(done.state, TaskState::Done);
    let note = done.result_note.unwrap();
    assert!(
        note.starts_with("All tests pass [31mok")
            && note.contains(
                "Files on build: folder /work/s1, branch terminator/s1, commit abcdef123456"
            )
            && note.contains("changes that are not in a commit"),
        "{note}"
    );
    assert_eq!(done.worktree_path, None, "no local folder");
    let run = f.place("a").run.unwrap();
    assert!(run.finished && run.commit == "abcdef1234567890");
    assert_eq!(f.task("b").state, TaskState::Claimed);
    assert_eq!(f.task("b").lease_until, None);
    // The free agent takes the last task; nobody gets a second one.
    f.tick(3);
    assert_eq!(f.host.prompts().len(), 3);
    assert_eq!(f.host.prompts()[2].0, "s1");
}

#[test]
fn a_lost_reply_never_sends_the_task_again_and_no_lease_frees_it() {
    let mut f = Fixture::new(&[("s1", "build"), ("s2", "gpu")]);
    f.add("a", "worker", &[]);
    f.host
        .answer(Answer::Error(CallError::Uncertain("Broken pipe".into())));
    f.tick(3);
    assert!(f.place("a").run.unwrap().turn.unknown);
    let mut conn = db::open_db(&f.dir).unwrap();
    assert_eq!(tasks::expire_leases(&mut conn).unwrap().len(), 0);
    assert_eq!(
        tasks::release_claims(&mut conn, &["a".into()])
            .unwrap()
            .len(),
        0
    );
    assert!(f.claim_here().is_none());
    f.host.answer(Answer::Done("Finished"));
    f.tick_after_poll_time();
    assert_eq!(f.task("a").state, TaskState::Done);
    assert_eq!(f.host.prompts().len(), 1, "one submission");
    assert_eq!(f.host.0.borrow().sent.len(), 2, "and one poll of that turn");
}

#[test]
fn a_result_that_cannot_be_read_waits_for_the_owner() {
    for (answer, why) in [
        (Answer::Error(CallError::Ended), "session ended"),
        (
            Answer::Failed("Unknown turn. Check the original session."),
            "does not know this turn",
        ),
        (Answer::OtherTurn, "Wrong agent or turn"),
    ] {
        let mut f = Fixture::new(&[("s1", "build"), ("s2", "build")]);
        f.add("a", "worker", &[]);
        f.host.answer(answer);
        f.tick(6);
        let task = f.task("a");
        assert_eq!(task.state, TaskState::Blocked, "{why}");
        let reason = task.block_reason.unwrap();
        assert!(
            reason.contains(why) && reason.contains("/work/s1"),
            "{reason}"
        );
        assert_eq!(f.host.prompts().len(), 1, "no other agent got it");
        assert!(!f.unblock("a", "lead"));
        assert!(f.unblock("a", "owner"));
        f.tick(4);
        assert_eq!(f.host.prompts().len(), 1);
        assert_eq!(f.claim_here().unwrap().key, "a", "it runs on this computer");
    }
}

#[test]
fn a_refused_prompt_fails_and_a_question_blocks_for_the_lead() {
    let mut f = Fixture::new(&[("s1", "build")]);
    f.add("a", "worker", &[]);
    f.host
        .answer(Answer::Error(CallError::Refused("Prompt too long".into())));
    f.tick(3);
    let task = f.task("a");
    assert_eq!(task.state, TaskState::Failed);
    assert!(task.result_note.unwrap().contains("Prompt too long"));
    assert!(!f.place("a").held && !f.place("a").in_flight());

    f.add("b", "worker", &[]);
    f.host
        .answer(Answer::Done("**RESULT: BLOCKED**\nWhich port?"));
    f.tick(3);
    let task = f.task("b");
    assert_eq!(task.state, TaskState::Blocked);
    assert!(task.block_reason.unwrap().starts_with("Which port?"));
    assert!(f.unblock("b", "lead"), "the lead can answer");
    assert!(f.claim_here().is_none(), "its files are on build");
    f.tick(3);
    assert_eq!(f.host.prompts().len(), 3);
}

#[test]
fn a_stop_keeps_the_turn_and_resume_only_reads_it() {
    let mut f = Fixture::new(&[("s1", "build")]);
    f.add("a", "worker", &[]);
    f.tick(2);
    f.restart();
    assert_eq!(f.task("a").state, TaskState::Claimed);
    let snapshot = f.snapshot();
    assert!(
        snapshot
            .recent_events
            .iter()
            .any(|e| e.summary.contains("still works on \"a\""))
    );
    f.host.answer(Answer::Done("Finished"));
    f.tick(2);
    assert_eq!(f.task("a").state, TaskState::Done);
    let turn = f.place("a").run.unwrap().turn.id;
    let hosts = f.host.0.borrow();
    assert!(
        matches!(&hosts.sent[..], [Action::Run { turn: first, .. }, Action::Poll { turn: second }]
            if *first == turn && *second == turn)
    );
}

#[test]
fn an_agent_that_is_not_ready_gets_nothing() {
    let mut f = Fixture::new(&[("s1", "build")]);
    f.add("a", "worker", &[]);
    f.host.0.borrow_mut().unready = Some(CallError::Uncertain("busy".into()));
    f.tick(5);
    assert_eq!(f.host.0.borrow().checked.len(), 1, "not in every look");
    assert_eq!(f.host.prompts().len(), 0);
    let told = |f: &Fixture| {
        f.snapshot()
            .recent_events
            .iter()
            .filter(|e| e.event_type == "remote_agent")
            .count()
    };
    assert_eq!(told(&f), 1);
    // A changed agent is out for good; the task stays for this computer.
    f.restart();
    f.host.0.borrow_mut().unready = Some(CallError::Refused("Verify the agent again".into()));
    f.tick(5);
    assert_eq!(f.host.prompts().len(), 0);
    assert_eq!(f.claim_here().unwrap().key, "a");
}

#[test]
fn a_task_follows_its_files_or_waits_with_the_reason() {
    let mut f = Fixture::new(&[("s1", "build"), ("s2", "gpu"), ("s3", "build")]);
    f.add("a", "worker", &[]);
    f.host.answer(Answer::Done("Built the parser"));
    f.tick(3);
    f.add("next", "worker", &["a"]);
    f.add("review", "reviewer", &["a"]);
    assert!(f.claim_here().is_none());
    f.tick(3);
    let prompts = f.host.prompts();
    assert_eq!(prompts.len(), 3, "gpu cannot take them");
    assert_eq!((prompts[1].0.as_str(), prompts[2].0.as_str()), ("s1", "s3"));
    let (next, review) = (&prompts[1].1, &prompts[2].1);
    assert!(
        next.contains("folder /work/s1, branch terminator/s1, commit abcdef1234567890")
            && next.contains("Built the parser"),
        "{next}"
    );
    assert!(review.contains("You are reviewer") && review.contains("Do review"));

    // One need on this computer, one on build: no place has both.
    f.add("here", "worker", &[]);
    assert_eq!(f.claim_here().unwrap().key, "here");
    let done = terminator_core::swarm::SettleInput {
        task_key: "here",
        done: true,
        actor: "worker-9",
        note: None,
    };
    transitions::settle_task(&mut db::open_db(&f.dir).unwrap(), &done).unwrap();
    f.add("both", "worker", &["a", "here"]);
    f.tick(2);
    let both = f.task("both");
    assert_eq!(both.state, TaskState::Blocked);
    let reason = both.block_reason.unwrap();
    assert!(
        reason.contains("this computer and build") || reason.contains("build and this computer"),
        "{reason}"
    );
    assert!(f.place("both").held);
}

#[test]
fn a_long_reply_goes_to_a_file() {
    let mut f = Fixture::new(&[("s1", "build")]);
    f.add("a", "worker", &[]);
    let long: &'static str = Box::leak("x".repeat(9000).into_boxed_str());
    f.host.answer(Answer::Done(long));
    f.tick(3);
    let note = f.task("a").result_note.unwrap();
    assert!(note.contains("Full reply:") && note.len() < 5000);
    let file = f.place("a").run.unwrap().turn.result.unwrap();
    assert!(file.starts_with(&f.dir));
    assert_eq!(std::fs::read_to_string(file).unwrap().len(), 9000);
}
