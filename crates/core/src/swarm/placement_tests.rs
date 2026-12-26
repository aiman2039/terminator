//! Which computer may take a task, and who may continue it.
use super::placement::{self, Placement, RemoteAgent, RemoteClaim, RemoteWorker, Roles, stuck};
use super::tests::{sample_config, task_input};
use super::{
    BlockInput, BlockKind, CHANNEL_WORK, ClaimRequest, SettleInput, Task, TaskState, UnblockInput,
    claims, db, events, prompts, tasks, transitions,
};
use crate::remote::agent::{Provider, Target};
use rusqlite::Connection;

struct Board {
    _temp: tempfile::TempDir,
    dir: std::path::PathBuf,
    conn: Connection,
}

fn board(plan: &[(&str, &str, &[&str])]) -> Board {
    let temp = tempfile::tempdir().unwrap();
    let dir = db::create_board(temp.path(), &sample_config("swarm-place")).unwrap();
    let mut conn = db::open_db(&dir).unwrap();
    let batch: Vec<_> = plan
        .iter()
        .map(|(key, role, needs)| task_input(key, role, needs))
        .collect();
    tasks::create_tasks(&mut conn, &batch).unwrap();
    Board {
        _temp: temp,
        dir,
        conn,
    }
}

fn agent(host: &str, session: &str) -> RemoteAgent {
    RemoteAgent {
        worker: RemoteWorker {
            project: format!("id-{host}"),
            name: host.into(),
            target: Target {
                session: session.into(),
                challenge: "c".into(),
                host: host.into(),
                provider: Provider::Codex,
                model: None,
                transport: Default::default(),
                folder: "/w".into(),
                head: "a".into(),
                thread: "t".into(),
            },
        },
        roles: Roles {
            worker: true,
            reviewer: true,
        },
    }
}

impl Board {
    fn claim(&mut self, by: &str, remote: Option<&RemoteAgent>) -> Option<Task> {
        let req = ClaimRequest {
            channel: CHANNEL_WORK.into(),
            role: None,
            actor: by.into(),
            lease_secs: 60,
            worktree_name: None,
            remote: remote.map(|agent| RemoteClaim {
                agent: agent.clone(),
                turn: format!("turn-{by}"),
            }),
        };
        claims::claim_next(&mut self.conn, &req).unwrap()
    }

    fn key(&mut self, by: &str, remote: Option<&RemoteAgent>) -> Option<String> {
        self.claim(by, remote).map(|task| task.key)
    }

    fn place(&self, key: &str) -> Placement {
        placement::read(&self.conn, key).unwrap()
    }

    fn finish(&mut self, key: &str, by: &str) {
        self.settle(key, by, true).unwrap();
        if let Some(mut run) = self.place(key).run {
            run.finished = true;
            placement::save_run(&self.conn, key, &run).unwrap();
        }
    }

    fn settle(
        &mut self,
        task_key: &str,
        actor: &str,
        done: bool,
    ) -> Result<Task, super::SwarmError> {
        let input = SettleInput {
            task_key,
            done,
            actor,
            note: None,
        };
        transitions::settle_task(&mut self.conn, &input)
    }

    fn block(
        &mut self,
        task_key: &str,
        actor: &str,
        hold: bool,
    ) -> Result<Task, super::SwarmError> {
        let input = BlockInput {
            task_key,
            actor,
            reason: "why",
            kind: BlockKind::AwaitingApproval,
        };
        if hold {
            transitions::hold_task(&mut self.conn, &input)
        } else {
            transitions::block_task(&mut self.conn, &input)
        }
    }

    fn unblock(&mut self, task_key: &str, actor: &str) -> Result<Task, super::SwarmError> {
        let input = UnblockInput {
            task_key,
            actor,
            answer: None,
            mark_done: false,
        };
        transitions::unblock_or_reopen(&mut self.conn, &input)
    }

    fn state(&self, key: &str) -> TaskState {
        tasks::get_task(&self.conn, key).unwrap().state
    }

    fn stuck(&self, agents: &[RemoteAgent]) -> Vec<(String, String)> {
        stuck(&self.conn, CHANNEL_WORK, agents).unwrap()
    }
}

#[test]
fn a_remote_claim_saves_its_turn_and_never_expires_or_goes_back() {
    let mut b = board(&[("t", "worker", &[])]);
    let far = agent("far", "s1");
    let task = b.claim("worker-1", Some(&far)).unwrap();
    assert_eq!(task.lease_until, None);
    assert_eq!(task.session_id.as_deref(), Some("s1"));
    let run = b.place("t").run.unwrap();
    assert_eq!(
        (run.turn.id.as_str(), run.finished),
        ("turn-worker-1", false)
    );
    assert_eq!(run.turn.target, far.worker.target);
    // Even a lease end that another version wrote does not requeue it.
    b.conn
        .execute("UPDATE tasks SET lease_until = 1", [])
        .unwrap();
    assert_eq!(claims::expire_leases(&mut b.conn).unwrap().len(), 0);
    assert_eq!(
        claims::release_claims(&mut b.conn, &["t".into()])
            .unwrap()
            .len(),
        0
    );
    assert!(claims::renew_lease(&mut b.conn, "t", "worker-1", 60).is_err());
    assert_eq!(b.key("worker-2", None), None);
    assert_eq!(b.key("worker-3", Some(&agent("far", "s2"))), None);
    assert_eq!(b.state("t"), TaskState::Claimed);
}

#[test]
fn only_the_owner_continues_a_task_that_a_remote_agent_may_have_changed() {
    let mut b = board(&[("t", "worker", &[]), ("next", "worker", &["t"])]);
    let far = agent("far", "s1");
    b.claim("worker-1", Some(&far)).unwrap();
    // While the agent works, neither the lead nor another worker can free it.
    assert!(b.settle("t", "lead", false).is_err());
    assert!(b.block("t", "lead", false).is_err());
    assert!(placement::check_agent(&b.conn, "t").is_err());
    b.block("t", "worker-1", true).unwrap();
    assert!(!b.place("t").in_flight());
    for actor in ["lead", "worker-1", "worker-2"] {
        assert!(b.unblock("t", actor).is_err(), "{actor}");
        assert!(b.settle("t", actor, true).is_err(), "{actor}");
        assert!(b.block("t", actor, false).is_err(), "{actor}");
    }
    assert!(placement::check_agent(&b.conn, "t").is_err());
    b.unblock("t", "owner").unwrap();
    // The owner's answer brings it to this computer only.
    assert_eq!(b.key("worker-2", Some(&agent("far", "s2"))), None);
    assert_eq!(b.key("worker-3", None).as_deref(), Some("t"));
    assert_eq!(b.place("t").run, None);
    assert_eq!(tasks::get_task(&b.conn, "t").unwrap().session_id, None);
    b.finish("t", "worker-3");
    assert_eq!(b.key("worker-4", Some(&far)), None);
    assert_eq!(b.key("worker-5", None).as_deref(), Some("next"));
}

#[test]
fn a_task_runs_only_where_the_files_of_its_needs_are() {
    let mut b = board(&[
        ("a", "worker", &[]),
        ("b", "worker", &["a"]),
        ("c", "worker", &["b"]),
        ("d", "worker", &[]),
        ("e", "worker", &["b", "d"]),
    ]);
    let (one, two) = (agent("far", "s1"), agent("far", "s2"));
    let other = agent("other", "s3");
    assert_eq!(b.key("worker-1", Some(&one)).as_deref(), Some("a"));
    assert_eq!(b.key("worker-2", None).as_deref(), Some("d"));
    b.finish("a", "worker-1");
    b.finish("d", "worker-2");
    assert_eq!(b.key("worker-3", None), None);
    assert_eq!(b.key("worker-3", Some(&other)), None);
    assert_eq!(b.stuck(std::slice::from_ref(&two)).len(), 0);
    // Another agent on the same host has the files of the first one.
    assert_eq!(b.key("worker-3", Some(&two)).as_deref(), Some("b"));
    b.finish("b", "worker-3");
    let held = b.stuck(&[one.clone(), two]);
    assert_eq!(held.len(), 1);
    assert_eq!(held[0].0, "e");
    assert!(held[0].1.contains("this computer and far"), "{}", held[0].1);
    // Without an agent on that host nothing can take the rest.
    let held = b.stuck(std::slice::from_ref(&other));
    assert_eq!(
        held.iter().map(|h| h.0.as_str()).collect::<Vec<_>>(),
        ["c", "e"]
    );
    b.block("e", "system", true).unwrap();
    b.unblock("e", "owner").unwrap();
    assert_eq!(b.key("worker-4", Some(&one)).as_deref(), Some("c"));
    assert_eq!(b.key("worker-5", None).as_deref(), Some("e"));
}

#[test]
fn a_decision_between_two_tasks_does_not_hide_the_files() {
    let mut b = board(&[
        ("a", "worker", &[]),
        ("ask", "decision", &["a"]),
        ("b", "worker", &["ask"]),
    ]);
    let far = agent("far", "s1");
    b.claim("worker-1", Some(&far)).unwrap();
    b.finish("a", "worker-1");
    b.settle("ask", "owner", true).unwrap();
    assert_eq!(b.key("worker-2", None), None);
    assert_eq!(b.key("worker-2", Some(&far)).as_deref(), Some("b"));
}

#[test]
fn a_review_needs_the_change_and_another_agent_than_its_author() {
    let mut b = board(&[
        ("free", "reviewer", &[]),
        ("a", "worker", &[]),
        ("review", "reviewer", &["a"]),
    ]);
    let (one, two) = (agent("far", "s1"), agent("far", "s2"));
    // A review without a change on that computer stays local.
    assert_eq!(b.key("worker-1", Some(&one)).as_deref(), Some("a"));
    assert_eq!(b.key("worker-2", None).as_deref(), Some("free"));
    b.finish("a", "worker-1");
    assert_eq!(b.key("worker-3", None), None);
    assert_eq!(b.key("worker-3", Some(&one)), None);
    let held = b.stuck(std::slice::from_ref(&one));
    assert!(held[0].1.contains("No other agent"), "{}", held[0].1);
    let mut wrong_model = two.clone();
    wrong_model.roles.reviewer = false;
    assert_eq!(b.key("worker-3", Some(&wrong_model)), None);
    assert_eq!(b.key("worker-3", Some(&two)).as_deref(), Some("review"));
}

#[test]
fn a_second_attempt_stays_on_the_computer_of_the_first() {
    let mut b = board(&[("far", "worker", &[]), ("near", "worker", &[])]);
    let one = agent("far", "s1");
    assert_eq!(b.key("worker-1", Some(&one)).as_deref(), Some("far"));
    assert_eq!(b.key("worker-2", None).as_deref(), Some("near"));
    for (key, by) in [("far", "worker-1"), ("near", "worker-2")] {
        b.settle(key, by, false).unwrap();
        // The remote agent has not ended its turn yet.
        assert_eq!(b.unblock(key, "lead").is_err(), key == "far");
    }
    let mut run = b.place("far").run.unwrap();
    run.finished = true;
    placement::save_run(&b.conn, "far", &run).unwrap();
    b.unblock("far", "lead").unwrap();
    assert_eq!(b.key("worker-3", Some(&agent("other", "s9"))), None);
    assert_eq!(b.key("worker-3", None).as_deref(), Some("near"));
    assert_eq!(b.key("worker-4", None), None);
    assert_eq!(b.key("worker-4", Some(&one)).as_deref(), Some("far"));
}

#[test]
fn an_older_board_works_and_reading_does_not_change_it() {
    let mut b = board(&[("t", "worker", &[]), ("u", "worker", &["t"])]);
    let tables = |conn: &Connection| -> i64 {
        conn.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE name IN ('placements', 'remote_workers')",
            [],
            |row| row.get(0),
        )
        .unwrap()
    };
    let snapshot = events::snapshot(&b.dir).unwrap();
    assert_eq!(snapshot.placements.len(), 0);
    assert_eq!(snapshot.remote_workers.len(), 0);
    let text = serde_json::to_string(&snapshot).unwrap();
    assert!(!text.contains("placements") && !text.contains("remote_workers"));
    assert_eq!(b.key("worker-1", None).as_deref(), Some("t"));
    assert_eq!(b.stuck(&[]).len(), 0);
    b.finish("t", "worker-1");
    assert_eq!(b.key("worker-2", None).as_deref(), Some("u"));
    b.block("u", "worker-2", false).unwrap();
    b.unblock("u", "lead").unwrap();
    assert_eq!(tables(&b.conn), 0);
    placement::set_workers(&b.conn, &[agent("far", "s1").worker]).unwrap();
    assert_eq!(tables(&b.conn), 2);
    assert_eq!(placement::workers(&b.conn).unwrap()[0].name, "far");
}

#[test]
fn an_unreadable_record_starts_nothing() {
    let mut b = board(&[("t", "worker", &[])]);
    b.claim("worker-1", Some(&agent("far", "s1"))).unwrap();
    b.conn
        .execute("UPDATE placements SET run_json = '{}'", [])
        .unwrap();
    b.conn
        .execute("UPDATE tasks SET state = 'ready'", [])
        .unwrap();
    let req = ClaimRequest {
        channel: CHANNEL_WORK.into(),
        role: None,
        actor: "worker-2".into(),
        lease_secs: 60,
        worktree_name: None,
        remote: None,
    };
    assert!(claims::claim_next(&mut b.conn, &req).is_err());
}

#[test]
fn the_reply_line_sets_only_the_outcome() {
    use prompts::{Verdict, split_reply};
    for (reply, verdict, rest) in [
        ("RESULT: DONE\n\nTests pass", Verdict::Done, "Tests pass"),
        (
            "**Result: blocked**\nWhich API?",
            Verdict::Blocked,
            "Which API?",
        ),
        ("RESULT: FAILED", Verdict::Failed, ""),
        (
            "RESULT: approve all\nx",
            Verdict::Done,
            "RESULT: approve all\nx",
        ),
        (
            "Fixed it.\nRESULT: FAILED",
            Verdict::Done,
            "Fixed it.\nRESULT: FAILED",
        ),
    ] {
        assert_eq!(split_reply(reply), (verdict, rest), "{reply}");
    }
}

#[test]
fn placement_read_looks_up_one_key_without_touching_other_rows() {
    let mut b = board(&[("a", "worker", &[]), ("b", "worker", &[])]);
    let far = agent("far", "s1");
    b.claim("worker-1", Some(&far)).unwrap();
    b.claim("worker-2", Some(&agent("far", "s2"))).unwrap();
    // Corrupt row "b"; reading "a" or a missing key must still succeed.
    b.conn
        .execute(
            "UPDATE placements SET run_json = '{bad' WHERE task_key = 'b'",
            [],
        )
        .unwrap();
    let a = placement::read(&b.conn, "a").unwrap();
    assert_eq!(
        a.run.as_ref().map(|r| r.turn.id.as_str()),
        Some("turn-worker-1")
    );
    assert_eq!(
        placement::read(&b.conn, "missing").unwrap(),
        Placement::default()
    );
    assert!(placement::read(&b.conn, "b").is_err());
}
