//! Observational agent hooks: `event`, `emit`, `cwd`, and `prompt`.
use crate::output::Output;
use anyhow::{Context, Result, bail, ensure};
use std::{io::Read, time::Duration};
use terminator_core::*;

/// The agent process found among this hook's ancestors.
struct Ancestry {
    parent: String,
    actual: Option<String>,
    ancestors: Vec<u32>,
    process: Option<agents::ProcessIdentity>,
}
impl Ancestry {
    fn empty(ancestors: Vec<u32>) -> Self {
        Self {
            parent: String::new(),
            actual: None,
            ancestors,
            process: None,
        }
    }
}
/// A process selected while walking the ancestors, before its identity is verified.
struct Candidate {
    pid: u32,
    start_time: u64,
    kind: Option<String>,
}

/// Inputs for building the daemon request a hook command delivers.
struct HookRequest<'a> {
    command: &'a str,
    args: &'a [String],
    sid: String,
    ancestry: Ancestry,
}

pub(crate) struct HookCommand;
impl HookCommand {
    pub(crate) fn run(args: &[String]) -> Result<()> {
        let command = args.first().context("Missing hook command")?;
        let mut paths = Self::paths(args)?;
        let ancestry = if command == "event"
            || command == "emit"
            || std::env::var_os("TERMINATOR_SESSION_ID").is_none()
        {
            Self::agent_parent()
        } else {
            Ancestry::empty(vec![])
        };
        if command == "event" && ancestry.parent.is_empty() {
            return Ok(());
        }
        let (sid, token) = Self::identify(&mut paths, &ancestry.ancestors)?;
        let Some(request) = Self::request(HookRequest {
            command,
            args,
            sid,
            ancestry,
        })?
        else {
            return Ok(());
        };
        let event = match &request {
            Request::Hook(event) => Some(event.clone()),
            _ => None,
        };
        // A permission prompt waits for this hook: send, wait only until
        // the daemon took the event (`hook_ack`), and exit.
        let fire_and_forget = event
            .as_ref()
            .is_some_and(|e| matches!(e.prompt, Some(remote_relay::PromptSignal::Open { .. })));
        let mut stream = match connect(&paths, request, Some(token.clone())) {
            Ok(stream) => stream,
            // No daemon answers: keep the event for the next one.
            Err(error) => {
                let Some(event) = event else {
                    return Err(error.into());
                };
                agent_workflow::spool::append(&paths.data, event, token, now())?;
                return Ok(());
            }
        };
        if fire_and_forget {
            crate::hook_ack::wait_for_ack(&mut stream);
            return Ok(());
        }
        stream.set_read_timeout(Some(Duration::from_millis(500)))?;
        let response: Response = read_frame(&mut stream)?;
        if command == "prompt"
            && let Response::Text(generation) = response
        {
            Output::line(generation);
        }
        Ok(())
    }
    /// Sends a usage-only event (`Request::HookUsage`) built from what the
    /// agent `kind` wrote about itself outside a hook (Claude Code's
    /// status-line input). Same identity as `event`, and inert in the same
    /// cases: outside an app-owned terminal, or under another agent. `Ok(true)`
    /// only when the daemon accepted it; older daemons reject the request.
    pub(crate) fn deliver_usage(
        args: &[String],
        kind: &str,
        payload: &serde_json::Value,
        usage: agent_workflow::AgentUsage,
    ) -> Result<bool> {
        let mut paths = Self::paths(args)?;
        let ancestry = Self::agent_parent();
        if ancestry.parent.is_empty() || ancestry.actual.as_deref().is_some_and(|a| a != kind) {
            return Ok(false);
        }
        let (sid, token) = Self::identify(&mut paths, &ancestry.ancestors)?;
        let Some(event) = terminator_integrations::usage_event(
            terminator_integrations::NormalizeInput {
                kind,
                session: &sid,
                parent: &ancestry.parent,
                payload,
            },
            Some(usage),
        ) else {
            return Ok(false);
        };
        let mut stream = connect(&paths, Request::HookUsage(event), Some(token))?;
        stream.set_read_timeout(Some(Duration::from_millis(500)))?;
        Ok(matches!(read_frame::<Response>(&mut stream)?, Response::Ok))
    }
    fn paths(args: &[String]) -> Result<Paths> {
        let named = Self::named_paths(args)?;
        // The daemon gives each of its terminals its session and its data
        // folder.
        let in_session = std::env::var_os("TERMINATOR_SESSION_ID").is_some()
            && std::env::var_os("TERMINATOR_DATA_DIR").is_some();
        let own = in_session.then(Paths::discover).transpose()?;
        Ok(Self::session_paths(own, named))
    }
    /// The hook command names the data folder of the installation that
    /// installed it. A terminal of another installation (an isolated data
    /// folder) reports to the daemon that started it; else its event goes
    /// to a daemon that does not know the session. A terminal of the named
    /// installation keeps the named folder (its own is a generation in it).
    fn session_paths(own: Option<Paths>, named: Paths) -> Paths {
        match own {
            Some(own) if !own.data.starts_with(&named.data) => own,
            _ => named,
        }
    }
    fn named_paths(args: &[String]) -> Result<Paths> {
        let mut paths = Paths::discover()?;
        if let Some(i) = args.iter().position(|a| a == "--data-dir") {
            let next = i.checked_add(1).context("Missing data path")?;
            paths.data = args.get(next).context("Missing data path")?.into();
        }
        if let Some(i) = args.iter().position(|a| a == "--runtime-dir") {
            let next = i.checked_add(1).context("Missing runtime path")?;
            paths.runtime = args.get(next).context("Missing runtime path")?.into();
        }
        Ok(paths)
    }
    fn identify(paths: &mut Paths, ancestors: &[u32]) -> Result<(String, String)> {
        if let (Ok(sid), Ok(token)) = (
            std::env::var("TERMINATOR_SESSION_ID"),
            std::env::var("TERMINATOR_SESSION_TOKEN"),
        ) {
            return Ok((sid, token));
        }
        // Some agents deliberately clear hook environments. Correlate only to an
        // actual live ancestor shell owned by this daemon, never by cwd or title.
        let session = match Self::session_for_pids(paths, ancestors) {
            Some(session) => session,
            None => Self::session_from_snapshot(paths, ancestors)?,
        };
        *paths = generations::owner_for(
            paths,
            &Request::History {
                session: session.clone(),
            },
        )?;
        Ok((session, paths.token()?))
    }
    /// Small lookup (`session-for-pids-v1`). `None` sends the caller to the
    /// full snapshot: older daemons reject the request, and sessions of other
    /// live generations are not in the active daemon's answer.
    fn session_for_pids(paths: &Paths, ancestors: &[u32]) -> Option<String> {
        let request = Request::SessionForPids {
            pids: ancestors.to_vec(),
        };
        match rpc(paths, request) {
            Ok(Response::Text(session)) => Some(session),
            _ => None,
        }
    }
    fn session_from_snapshot(paths: &Paths, ancestors: &[u32]) -> Result<String> {
        let Response::State(state) = rpc(paths, Request::Snapshot)? else {
            bail!("No session inventory")
        };
        let matches: Vec<_> = state
            .sessions
            .iter()
            .filter(|s| s.lifecycle.live() && s.pid.is_some_and(|pid| ancestors.contains(&pid)))
            .collect();
        ensure!(
            matches.len() == 1,
            "Hook ancestry must identify exactly one owned session"
        );
        let session = matches
            .first()
            .copied()
            .context("Hook ancestry must identify exactly one owned session")?;
        Ok(session.id.clone())
    }
    fn request(input: HookRequest<'_>) -> Result<Option<Request>> {
        let HookRequest {
            command,
            args,
            sid,
            ancestry,
        } = input;
        if command == "prompt" {
            return Ok(Some(Self::prompt_request(args, sid)?));
        }
        if command == "cwd" {
            return Ok(Some(Request::Cwd {
                session: sid,
                path: args.get(1).context("Missing cwd")?.into(),
            }));
        }
        let data = Self::read_payload()?;
        if command == "emit" {
            let mut event: HookEvent = serde_json::from_slice(&data)?;
            event.terminal_session_id = sid;
            // Ancestor-supplied identity; the daemon verifies it against live
            // presence before linking lifecycle to a detected process.
            event.process = ancestry.process;
            return Ok(Some(Request::Hook(event)));
        }
        let kind = args.get(1).context("Missing adapter")?;
        let payload: serde_json::Value = serde_json::from_slice(&data)?;
        // Grok imports Claude hooks. Avoid treating those imported hooks as Claude events.
        if ancestry.actual.as_deref().is_some_and(|a| a != kind) {
            return Ok(None);
        }
        let Some(mut event) =
            terminator_integrations::normalize(terminator_integrations::NormalizeInput {
                kind,
                session: &sid,
                parent: &ancestry.parent,
                payload: &payload,
            })?
        else {
            return Ok(None);
        };
        event.process = ancestry.process;
        Ok(Some(Request::Hook(event)))
    }
    fn prompt_request(args: &[String], sid: String) -> Result<Request> {
        if args.get(1).is_some_and(|s| s == "begin") {
            return Ok(Request::ShellCommand { session: sid });
        }
        Ok(Request::ShellPrompt {
            session: sid,
            generation: args.get(1).context("Missing prompt generation")?.parse()?,
            jobs_empty: args.get(2).is_some_and(String::is_empty),
        })
    }
    fn read_payload() -> Result<Vec<u8>> {
        // Bound stdin time as well as bytes: a misbehaving hook must not hang a CLI.
        // Connor sends a tool call's input and result, so the bound allows more
        // than the other agents' small hook payloads.
        let limit = 2_097_152usize;
        let take = u64::try_from(limit.saturating_add(1)).unwrap_or(u64::MAX);
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut data = Vec::new();
            let r = std::io::stdin().take(take).read_to_end(&mut data);
            let _ = tx.send((r, data));
        });
        let (r, data) = rx.recv_timeout(Duration::from_millis(500))?;
        r?;
        if data.len() > limit {
            bail!("Payload too large")
        }
        Ok(data)
    }
    /// PIDs of this process's ancestors, nearest first.
    pub(crate) fn ancestors() -> Vec<u32> {
        Self::agent_parent().ancestors
    }
    fn agent_parent() -> Ancestry {
        use sysinfo::System;
        let Ok(mut system) = System::new() else {
            return Ancestry::empty(Vec::new());
        };
        let (ancestors, selected) = Self::walk_ancestors(&mut system, Self::parent_pid());
        if let Some(candidate) = selected
            && let Some((identity, process)) = Self::verify(&mut system, &candidate)
        {
            return Ancestry {
                parent: identity,
                actual: candidate.kind,
                ancestors,
                process: Some(process),
            };
        }
        // No guessed PID-only ownership when process inspection is unavailable.
        Ancestry::empty(ancestors)
    }
    #[cfg(unix)]
    fn parent_pid() -> sysinfo::Pid {
        sysinfo::Pid::from_u32(std::os::unix::process::parent_id())
    }
    #[cfg(not(unix))]
    fn parent_pid() -> sysinfo::Pid {
        use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
        let Ok(mut system) = System::new() else {
            return Pid::from_u32(0);
        };
        let current = Pid::from_u32(std::process::id());
        system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[current]),
            false,
            ProcessRefreshKind::nothing(),
        );
        Pid::from_u32(
            system
                .process(current)
                .and_then(|process| process.parent())
                .map(|parent| parent.as_u32())
                .unwrap_or(0),
        )
    }
    fn walk_ancestors(
        system: &mut sysinfo::System,
        mut pid: sysinfo::Pid,
    ) -> (Vec<u32>, Option<Candidate>) {
        use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, UpdateKind};
        let mut ancestors = Vec::new();
        let mut selected = None;
        for _ in 0..16 {
            if ancestors.contains(&pid.as_u32()) {
                break;
            }
            system.refresh_processes_specifics(
                ProcessesToUpdate::Some(&[pid]),
                true,
                ProcessRefreshKind::nothing()
                    .with_exe(UpdateKind::Always)
                    .with_cmd(UpdateKind::Always),
            );
            let Some(process) = system.process(pid) else {
                break;
            };
            ancestors.push(pid.as_u32());
            if selected.is_none() {
                selected = Self::candidate(pid, process);
            }
            let Some(next) = process.parent().filter(|p| p.as_u32() > 1) else {
                break;
            };
            pid = next;
        }
        (ancestors, selected)
    }
    fn candidate(pid: sysinfo::Pid, process: &sysinfo::Process) -> Option<Candidate> {
        let executable = process
            .exe()
            .and_then(|p| p.file_name())
            .unwrap_or(process.name())
            .to_string_lossy();
        if [
            "sh",
            "bash",
            "zsh",
            "dash",
            "fish",
            "env",
            "terminator-hook",
        ]
        .contains(&executable.as_ref())
        {
            return None;
        }
        let executable_name = executable.as_ref();
        let command = process
            .cmd()
            .iter()
            .map(|arg| arg.to_string_lossy())
            .collect::<Vec<_>>();
        let argv = command
            .iter()
            .map(std::convert::AsRef::as_ref)
            .collect::<Vec<_>>();
        let kind = agents::match_agent(executable_name, &argv)
            .filter(|kind| terminator_integrations::AGENTS.contains(kind))
            .map(std::string::ToString::to_string);
        Some(Candidate {
            pid: pid.as_u32(),
            start_time: process.start_time(),
            kind,
        })
    }
    fn verify(
        system: &mut sysinfo::System,
        candidate: &Candidate,
    ) -> Option<(String, agents::ProcessIdentity)> {
        use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate};
        let Candidate {
            pid, start_time, ..
        } = *candidate;
        let out = bounded_output(Self::lstart_command(pid), Duration::from_millis(500)).ok()?;
        let selected_pid = Pid::from_u32(pid);
        system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[selected_pid]),
            true,
            ProcessRefreshKind::nothing(),
        );
        if !out.status.success()
            || !system
                .process(selected_pid)
                .is_some_and(|p| p.start_time() == start_time)
        {
            return None;
        }
        let identity = Self::legacy_identity(pid, &out.stdout)?;
        Some((identity, agents::ProcessIdentity { pid, start_time }))
    }
    /// `ps lstart` in the C locale: other locales print a different field count.
    fn lstart_command(pid: u32) -> std::process::Command {
        let mut cmd = std::process::Command::new("ps");
        cmd.args(["-p", &pid.to_string(), "-o", "lstart="])
            .env("LC_ALL", "C");
        cmd
    }
    fn legacy_identity(pid: u32, text: &[u8]) -> Option<String> {
        let text = std::str::from_utf8(text).ok()?;
        let parts = text.split_whitespace().collect::<Vec<_>>();
        (parts.len() == 5).then(|| format!("{pid}:{}", parts.join("-")))
    }
}

#[cfg(test)]
mod identity_tests {
    use super::*;
    #[test]
    fn legacy_identity_is_preserved_without_pid_only_fallback() {
        assert_eq!(
            HookCommand::legacy_identity(42, b"Tue Sep  8 10:11:12 2026\n").as_deref(),
            Some("42:Tue-Sep-8-10:11:12-2026")
        );
        assert!(HookCommand::legacy_identity(42, b"").is_none());
        assert!(HookCommand::legacy_identity(42, b"42").is_none());
    }
    #[test]
    fn terminal_of_another_installation_reports_to_its_own_daemon() {
        let named = Paths::at("/data/installed".into());
        let pick = |own: Option<&str>| {
            let own = own.map(|data| Paths::at(data.into()));
            HookCommand::session_paths(own, named.clone()).data
        };
        // Not in a Terminator terminal: the named installation.
        assert_eq!(pick(None), named.data);
        // A terminal of the named installation (a generation in it).
        assert_eq!(pick(Some("/data/installed/generations/g1")), named.data);
        assert_eq!(pick(Some("/data/installed")), named.data);
        // A terminal of an isolated installation: its own daemon.
        let isolated = std::path::PathBuf::from("/tmp/terminator-ux");
        assert_eq!(pick(Some("/tmp/terminator-ux")), isolated);
    }
    #[test]
    fn process_start_query_uses_c_locale() {
        let cmd = HookCommand::lstart_command(42);
        assert!(
            cmd.get_envs()
                .any(|(k, v)| k == "LC_ALL" && v == Some("C".as_ref()))
        );
    }
}
