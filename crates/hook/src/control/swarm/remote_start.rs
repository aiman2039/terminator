//! The remote agents of `swarm start --remote`. The user's Start is the
//! consent to send them tasks. Nothing here connects, starts or verifies an
//! agent, and the runner checks each agent again before each task.
use super::{super::lookup::Ctl, commands::Commands};
use anyhow::{Context, Result, ensure};
use std::collections::BTreeSet;
use terminator_core::{
    Paths, Project, State,
    flow::machines::Wanted,
    remote::agent::{self, Target},
    swarm::placement::{MAX_REMOTE_WORKERS, RemoteWorker},
    worktrees,
};

pub(super) fn select(
    paths: &Paths,
    project: &Project,
    (json, commands): (Option<&str>, &Commands),
) -> Result<Vec<RemoteWorker>> {
    let Some(json) = json else {
        return Ok(Vec::new());
    };
    let targets: Vec<Target> = serde_json::from_str(json).context("Read --remote")?;
    if targets.is_empty() {
        return Ok(Vec::new());
    }
    Ctl::connect(paths)?.capability(agent::CAPABILITY)?;
    let head = worktrees::resolve_start(&project.path, "HEAD")?;
    check(&Ctl::snapshot(paths)?, targets, (&head, commands))
}

fn check(
    state: &State,
    targets: Vec<Target>,
    (head, commands): (&str, &Commands),
) -> Result<Vec<RemoteWorker>> {
    ensure!(
        targets.len() <= MAX_REMOTE_WORKERS,
        "Select at most {MAX_REMOTE_WORKERS} remote agents"
    );
    let wanted = Wanted::from_command(&commands.worker).with_context(|| {
        format!(
            "Remote workers need a plain codex or claude worker command, not {:?}",
            commands.worker
        )
    })?;
    let mut used = BTreeSet::new();
    targets
        .into_iter()
        .map(|target| {
            let host = &target.host;
            ensure!(
                used.insert(target.session.clone()),
                "Select each remote agent one time"
            );
            ensure!(
                wanted.accepts(&target),
                "Workers need {}. The agent on {host} is different.",
                wanted.label()
            );
            ensure!(
                !head.is_empty() && target.head == head,
                "The agent on {host} has a different base commit"
            );
            let session = state
                .sessions
                .iter()
                .find(|s| s.id == target.session && s.lifecycle.live())
                .filter(|s| s.remote.as_ref().is_some_and(|remote| remote.agent))
                .with_context(|| format!("The agent on {host} is not connected"))?;
            let name = state
                .projects
                .iter()
                .find(|p| p.id == session.project_id)
                .map_or_else(|| host.clone(), |p| p.name.clone());
            Ok(RemoteWorker {
                project: session.project_id.clone(),
                name,
                target,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn target(session: &str) -> Target {
        serde_json::from_value(json!({
            "session": session, "challenge": "c", "host": "build", "provider": "codex",
            "folder": "/w", "head": "abc", "thread": "t"
        }))
        .unwrap()
    }

    fn state() -> State {
        let session = |id: &str, agent: bool, live: bool| {
            let lifecycle = if live {
                terminator_core::Lifecycle::Running
            } else {
                terminator_core::Lifecycle::Ended
            };
            serde_json::from_value(json!({
                "id": id, "project_id": "p", "label": "agent", "cwd": "/",
                "kind": terminator_core::SessionKind::Shell, "file": null,
                "lifecycle": lifecycle, "created": 0, "exit_code": null, "rows": 24,
                "cols": 80, "generation": "g", "truncated": false, "cwd_confirmed": false,
                "remote": {"agent": agent, "ssh": {"host": "build"}, "root": "/",
                           "cwd": "/", "editor_socket": null}
            }))
            .unwrap()
        };
        State {
            sessions: vec![
                session("s1", true, true),
                session("s2", true, true),
                session("shell", false, true),
                session("old", true, false),
            ],
            ..Default::default()
        }
    }

    fn commands(worker: &str) -> Commands {
        Commands {
            lead: None,
            worker: worker.into(),
            reviewer: None,
        }
    }

    #[test]
    fn only_a_live_verified_agent_of_the_worker_role_is_selected() {
        let run = |ids: &[&str], head: &str, worker: &str| {
            let targets = ids.iter().map(|id| target(id)).collect();
            check(&state(), targets, (head, &commands(worker)))
        };
        let two = run(&["s1", "s2"], "abc", "codex").unwrap();
        assert_eq!(two.len(), 2);
        assert_eq!(
            (two[0].project.as_str(), two[0].name.as_str()),
            ("p", "build")
        );
        for (ids, head, worker, problem) in [
            (&["s1", "s1"][..], "abc", "codex", "one time"),
            (&["s1"], "def", "codex", "base commit"),
            (&["s1"], "abc", "claude", "different"),
            (&["s1"], "abc", "codex -m x", "different"),
            (&["s1"], "abc", "make work", "plain codex or claude"),
            (&["shell"], "abc", "codex", "not connected"),
            (&["old"], "abc", "codex", "not connected"),
            (&["gone"], "abc", "codex", "not connected"),
        ] {
            let error = format!("{:#}", run(ids, head, worker).unwrap_err());
            assert!(error.contains(problem), "{ids:?} {worker}: {error}");
        }
    }
}
