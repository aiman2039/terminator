//! Open permission prompts per agent run, from hook events only
//! (`permission-reply-v1`). Memory only: a restarted daemon knows no prompt,
//! so the phone gets no Allow until the next `PermissionRequest`.
//!
//! The iPhone may answer a prompt only when all of these hold: exactly one
//! prompt is open for the run, it is the one the phone showed (`event_seq`),
//! no hook event of that run came after it, no PTY input of the session came
//! after it, no other run of the session (a subagent) has an open prompt
//! that could be the one on screen, and the notice was not answered from a
//! phone before.
//!
//! A prompt keeps its full details (`permission-details-v1`) only while the
//! phone may still answer it: a newer event, an answer, later PTY input or
//! the session's end removes them.
#[path = "gate_clean.rs"]
mod clean;

use clean::sanitize_signal;
use std::collections::{HashMap, VecDeque};
use terminator_core::AgentState;
use terminator_core::remote_relay::PromptSignal;
use terminator_relay_proto::app::Permission;
use terminator_relay_proto::permission::{self, Details, Field};

/// Notices answered from a phone, kept for the one-use rule.
const USED: usize = 256;
/// Agent runs kept; runs with no open prompt go first.
const RUNS: usize = 512;

/// Why the gate refused.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Closed {
    /// Answered before, a newer event, input since, or not exactly one open.
    Stale,
    /// Allow asked for a prompt the phone cannot show in full, or for a menu.
    Truncated,
    /// The prompt has no full details, or the phone showed other ones.
    Details,
}

#[derive(Clone, Debug)]
struct Open {
    key: String,
    tool: String,
    summary: String,
    truncated: bool,
    /// Every field in full, when the phone can show them.
    details: Option<Vec<Field>>,
    seq: u64,
}

/// What `take` changed, for an undo when the key cannot be queued.
#[derive(Clone)]
pub(crate) struct Ticket {
    open: Vec<Open>,
    removed: Option<String>,
    last: u64,
}

impl Ticket {
    pub(crate) fn last(&self) -> u64 {
        self.last
    }
}

#[derive(Default, Debug)]
struct Run {
    /// Tick of the newest hook event of this run that counts.
    last: u64,
    open: Vec<Open>,
    /// The prompt tick whose key is reserved for a queued writer.
    reserved: Option<u64>,
    /// Request IDs seen in this run and the identity they carried.
    seen_requests: HashMap<String, (String, String)>,
    /// Insertion order for bounded eviction of `seen_requests`.
    seen_order: VecDeque<String>,
    /// A request ID carried two different identities: no phone answer.
    conflict: bool,
}

/// One hook event as the gate sees it.
pub(crate) struct HookMark<'a> {
    pub session: &'a str,
    pub invocation: &'a str,
    pub state: AgentState,
    pub request_id: Option<&'a str>,
    /// True for the parent invocation, false for a subagent child.
    pub root: bool,
    pub signal: Option<&'a PromptSignal>,
    /// False for a spooled event older than the phone limit: it never opens
    /// a prompt the phone may answer.
    pub fresh: bool,
}

#[derive(Default)]
pub(crate) struct Gate {
    /// One clock for hook events and PTY input, so their order is known.
    tick: u64,
    runs: HashMap<(String, String), Run>,
    used: VecDeque<String>,
}

impl Gate {
    pub(crate) fn next_tick(&mut self) -> u64 {
        self.tick = self.tick.saturating_add(1);
        self.tick
    }

    /// Records one applied hook event. A reminder changes nothing.
    // sarah-allow(large_function, deep_function): one hook event updates open prompts and request history
    pub(crate) fn on_hook(&mut self, mark: &HookMark<'_>) {
        let signal = mark.signal.map(sanitize_signal);
        if signal.as_ref() == Some(&PromptSignal::Reminder) {
            return;
        }
        // An exact duplicate request changes neither the open list nor the
        // freshness tick. A conflicting body under the same ID withholds.
        if let Some(PromptSignal::Open { key, summary, .. }) = signal.as_ref()
            && let Some(request_id) = mark.request_id
            && let Some(run) = self
                .runs
                .get(&(mark.session.to_owned(), mark.invocation.to_owned()))
            && let Some((old_key, old_summary)) = run.seen_requests.get(request_id)
            && old_key == key
            && old_summary == summary
        {
            return;
        }
        if mark.root
            && (matches!(
                mark.state,
                AgentState::Completed | AgentState::Failed | AgentState::Stopped
            ) || signal.as_ref() == Some(&PromptSignal::ClearAll))
        {
            for ((session, _), run) in &mut self.runs {
                if session == mark.session {
                    run.open.clear();
                    run.conflict = false;
                    run.seen_requests.clear();
                    run.seen_order.clear();
                }
            }
        }
        let tick = self.next_tick();
        let run = self
            .runs
            .entry((mark.session.to_owned(), mark.invocation.to_owned()))
            .or_default();
        run.last = tick;
        run.reserved = None;
        // The phone can never answer an older prompt of this run again.
        for open in &mut run.open {
            open.details = None;
        }
        match signal.as_ref() {
            Some(PromptSignal::Open {
                key,
                tool,
                summary,
                truncated,
                details,
                ..
            }) => {
                let duplicate = if let Some(request_id) = mark.request_id {
                    if let Some((old_key, old_summary)) = run.seen_requests.get(request_id) {
                        if old_key != key || old_summary != summary {
                            run.conflict = true;
                        }
                        true
                    } else {
                        while run.seen_order.len() >= 512 {
                            if let Some(oldest) = run.seen_order.pop_front() {
                                run.seen_requests.remove(&oldest);
                            }
                        }
                        run.seen_order.push_back(request_id.to_owned());
                        run.seen_requests
                            .insert(request_id.to_owned(), (key.clone(), summary.clone()));
                        false
                    }
                } else {
                    false
                };
                if mark.fresh && !duplicate {
                    run.open.push(Open {
                        key: key.clone(),
                        tool: tool.clone(),
                        summary: summary.clone(),
                        truncated: truncated.unwrap_or(true),
                        details: (!details.is_empty()).then(|| details.clone()),
                        seq: tick,
                    });
                }
            }
            Some(PromptSignal::Close { key }) => {
                if let Some(i) = run.open.iter().position(|o| o.key == *key) {
                    run.open.remove(i);
                }
                if run.open.is_empty() {
                    run.conflict = false;
                }
            }
            Some(PromptSignal::ClearAll) => {
                run.open.clear();
                run.conflict = false;
                run.seen_requests.clear();
                run.seen_order.clear();
            }
            _ => {}
        }
        if matches!(
            mark.state,
            AgentState::Completed | AgentState::Failed | AgentState::Stopped
        ) {
            run.open.clear();
            run.conflict = false;
            run.seen_requests.clear();
            run.seen_order.clear();
        }
        self.trim();
    }

    fn trim(&mut self) {
        if self.runs.len() <= RUNS {
            return;
        }
        self.runs
            .retain(|_, run| run.reserved.is_some() || !run.open.is_empty());
    }

    #[cfg(test)]
    pub(crate) fn open_keys(&self, session: &str, invocation: &str) -> Vec<String> {
        self.runs
            .get(&(session.to_owned(), invocation.to_owned()))
            .map(|run| run.open.iter().map(|o| o.key.clone()).collect())
            .unwrap_or_default()
    }

    fn single(&self, session: &str, invocation: &str) -> Option<(&Run, &Open)> {
        let run = self
            .runs
            .get(&(session.to_owned(), invocation.to_owned()))?;
        match run.open.as_slice() {
            [open] => Some((run, open)),
            _ => None,
        }
    }

    /// True when another run of `session` has an open prompt: its dialog may
    /// sit in front of this run's, so a key could answer the wrong one.
    fn other_open(&self, session: &str, invocation: &str) -> bool {
        self.runs
            .iter()
            .any(|((s, i), run)| s == session && i != invocation && !run.open.is_empty())
    }

    /// The prompt the phone may show for `notice`, if it may answer it now.
    pub(crate) fn permission(
        &self,
        notice: &str,
        (session, invocation): (&str, &str),
        last_input: u64,
    ) -> Option<Permission> {
        let (run, open) = self.single(session, invocation)?;
        let answerable = !run.conflict
            && run.last == open.seq
            && last_input < open.seq
            && !self.other_open(session, invocation)
            && !self.used.iter().any(|n| n == notice);
        answerable.then(|| Permission {
            tool: open.tool.clone(),
            summary: open.summary.clone(),
            event_seq: open.seq,
            truncated: open.truncated,
            details: open.details.is_some(),
        })
    }

    /// The prompt of `permission`, only while it is the one of `event_seq`.
    fn current(
        &self,
        notice: &str,
        run: (&str, &str),
        (event_seq, last_input): (u64, u64),
    ) -> Result<Permission, Closed> {
        self.permission(notice, run, last_input)
            .filter(|shown| shown.event_seq == event_seq)
            .ok_or(Closed::Stale)
    }

    /// The full details of the prompt the phone may answer now.
    pub(crate) fn details(
        &self,
        notice: &str,
        run: (&str, &str),
        seen: (u64, u64),
    ) -> Result<Details, Closed> {
        let shown = self.current(notice, run, seen)?;
        let fields = self
            .single(run.0, run.1)
            .and_then(|(_, open)| open.details.clone())
            .ok_or(Closed::Details)?;
        Ok(Details {
            tool: shown.tool,
            event_seq: shown.event_seq,
            fields,
        })
    }

    /// Sessions with an open prompt that keeps details.
    pub(crate) fn detailed_sessions(&self) -> Vec<String> {
        self.runs
            .iter()
            .filter(|(_, run)| run.open.iter().any(|open| open.details.is_some()))
            .map(|((session, _), _)| session.clone())
            .collect()
    }

    /// Removes the details of prompts of `session` older than tick `before`
    /// (later PTY input, or the end of the session).
    pub(crate) fn forget_details(&mut self, session: &str, before: u64) {
        for ((of, _), run) in &mut self.runs {
            if of == session {
                for open in run.open.iter_mut().filter(|open| open.seq < before) {
                    open.details = None;
                }
            }
        }
    }

    /// Checks every rule and, when they hold, uses the notice and closes the
    /// prompt; the caller then sends the key. `seen` is the phone's
    /// `event_seq` and the session's last input tick. An Allow for a
    /// truncated summary is refused; Deny stays allowed.
    pub(crate) fn take(
        &mut self,
        notice: &str,
        run: (&str, &str),
        (event_seq, last_input, allow): (u64, u64, bool),
    ) -> Result<Ticket, Closed> {
        let shown = self.current(notice, run, (event_seq, last_input))?;
        if allow && shown.truncated {
            return Err(Closed::Truncated);
        }
        self.close(notice, run)
    }

    /// `take` for an Allow of the full details with hash `shown`: they must
    /// be exactly those of the open prompt. The summary may be cut.
    pub(crate) fn take_details(
        &mut self,
        notice: &str,
        run: (&str, &str),
        (seen, shown): ((u64, u64), [u8; 32]),
    ) -> Result<Ticket, Closed> {
        let open = self.details(notice, run, seen)?;
        if permission::hash(&open.tool, &open.fields) != shown {
            return Err(Closed::Details);
        }
        self.close(notice, run)
    }

    /// Uses the notice and closes the prompt of a checked answer.
    fn close(&mut self, notice: &str, run: (&str, &str)) -> Result<Ticket, Closed> {
        let Some(entry) = self.runs.get_mut(&(run.0.to_owned(), run.1.to_owned())) else {
            return Err(Closed::Stale);
        };
        let open = std::mem::take(&mut entry.open);
        let last = entry.last;
        entry.reserved = Some(last);
        entry.conflict = false;
        let removed = if self.used.len() >= USED {
            self.used.pop_front()
        } else {
            None
        };
        self.used.push_back(notice.to_owned());
        Ok(Ticket {
            open,
            removed,
            last,
        })
    }

    /// Restores what `take` changed when its key is not written.
    pub(crate) fn rollback(&mut self, notice: &str, run: (&str, &str), ticket: Ticket) {
        if let Some(entry) = self.runs.get_mut(&(run.0.to_owned(), run.1.to_owned()))
            && entry.reserved == Some(ticket.last)
        {
            if entry.open.is_empty() {
                entry.open = ticket.open;
            }
            entry.reserved = None;
        }
        let mut removed = false;
        if let Some(position) = self.used.iter().position(|n| n == notice) {
            self.used.remove(position);
            removed = true;
        }
        if removed && let Some(evicted) = ticket.removed {
            self.used.push_front(evicted);
            while self.used.len() > USED {
                self.used.pop_back();
            }
        }
    }

    /// True when no newer hook event of `run` changed the prompt it reserved.
    pub(crate) fn reserved(&self, run: (&str, &str), last: u64) -> bool {
        self.runs
            .get(&(run.0.to_owned(), run.1.to_owned()))
            .is_some_and(|entry| {
                entry.last == last && entry.open.is_empty() && entry.reserved == Some(last)
            })
    }

    /// Ends a reservation after its key write succeeded or failed.
    pub(crate) fn finish(&mut self, run: (&str, &str), last: u64) {
        if let Some(entry) = self.runs.get_mut(&(run.0.to_owned(), run.1.to_owned()))
            && entry.reserved == Some(last)
        {
            entry.reserved = None;
            self.trim();
        }
    }
}

/// The fixed keys at the permission prompt: allow once, deny. Tested with
/// Claude Code 2.x and Codex 0.177. Never Enter, never "always allow".
pub(crate) fn key_for(agent: &str, allow: bool) -> Option<&'static [u8]> {
    match agent {
        "claude" | "codex" => Some(if allow { b"1" } else { b"\x1b" }),
        _ => None,
    }
}

#[cfg(test)]
#[path = "gate_properties.rs"]
mod properties;
