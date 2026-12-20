//! Session card activity for `hosts_info`: the agent's or program's step,
//! the time of its last change, and the agent turns completed today.
//! Display only: never a lifecycle, notice or notification source.
use terminator_core::{AgentState, State};

/// Longest activity line (characters).
pub(crate) const MAX_ACTIVITY: usize = 160;

/// Agent turns completed since local midnight. Memory only.
#[derive(Debug, Default)]
pub(crate) struct DoneToday {
    /// Unix seconds of the next local midnight of the counted day.
    day_end: u64,
    count: u32,
}

impl DoneToday {
    /// Counts one completed turn at `now`.
    pub(crate) fn record(&mut self, now: u64) {
        let day_end = next_midnight(now);
        if day_end != self.day_end {
            self.day_end = day_end;
            self.count = 0;
        }
        self.count = self.count.saturating_add(1);
    }

    /// Turns completed on the local day of `now`.
    pub(crate) fn count(&self, now: u64) -> u32 {
        if self.day_end == next_midnight(now) {
            self.count
        } else {
            0
        }
    }
}

/// Unix seconds of the next local midnight after `now`.
fn next_midnight(now: u64) -> u64 {
    #[cfg(unix)]
    if let Some(secs) = terminator_sys::seconds_until_tomorrow_at(now, 0) {
        return now.saturating_add(secs);
    }
    const DAY: u64 = 86_400;
    now.saturating_sub(now % DAY).saturating_add(DAY)
}

/// The first non-empty line of `text`.
fn first_line(text: &str) -> Option<&str> {
    text.lines().map(str::trim).find(|line| !line.is_empty())
}

/// The current step a hook reported for the session's newest live agent:
/// the summary of its newest notice in the same state (a permission or
/// question, or the final message of a completed turn). `None` while it
/// runs, since running hooks carry no step text.
pub(crate) fn agent_step(state: &State, agent: &terminator_core::Agent) -> Option<String> {
    if agent.state == AgentState::Running {
        return None;
    }
    state
        .notifications
        .iter()
        .filter(|n| {
            n.session_id == agent.session_id
                && n.invocation_id == agent.invocation_id
                && n.state == agent.state
        })
        .max_by_key(|n| n.created)
        .and_then(|n| first_line(&n.summary))
        .map(str::to_owned)
}

/// The program status message (OSC 7501) of a session without a hook agent.
pub(crate) fn program_step(state: &State, session: &str) -> Option<String> {
    let status = state.program_status.get(session)?;
    [status.message.as_deref(), status.title.as_deref()]
        .into_iter()
        .flatten()
        .find_map(first_line)
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn done_today_counts_within_one_local_day_and_resets_after_it() {
        let now = 1_750_000_000;
        let mut done = DoneToday::default();
        assert_eq!(done.count(now), 0);
        done.record(now);
        done.record(now.saturating_add(1));
        assert_eq!(done.count(now.saturating_add(2)), 2);
        let tomorrow = next_midnight(now).saturating_add(60);
        assert_eq!(done.count(tomorrow), 0);
        done.record(tomorrow);
        assert_eq!(done.count(tomorrow), 1);
    }
}
