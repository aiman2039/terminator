//! Formal, property-based checks of the permission gate (`permission-reply-v1`).
//!
//! The properties below are the safety rules from the module doc and
//! `docs/formal/PermissionGate.tla`: no answer without a fresh single open
//! prompt, no answer after newer input or a newer hook event, no second
//! answer for one notice, no Allow for a truncated summary, and rollback
//! restores exactly what `take` changed.
use super::*;
use proptest::prelude::*;

const SESSION: &str = "s";
const INVOCATION: &str = "a";
const RUN: (&str, &str) = (SESSION, INVOCATION);
const MAX_SEEN: usize = 512;

fn key_of(n: u8) -> String {
    format!("tool-{}", n.saturating_add(1))
}

fn notice(n: u8) -> String {
    format!("n{n}")
}

#[expect(
    clippy::too_many_arguments,
    reason = "test helper carries the hook mark fields"
)]
fn mark<'a>(
    state: AgentState,
    signal: &'a PromptSignal,
    request_id: Option<&'a str>,
    root: bool,
    fresh: bool,
) -> HookMark<'a> {
    HookMark {
        session: SESSION,
        invocation: INVOCATION,
        state,
        request_id,
        root,
        signal: Some(signal),
        fresh,
    }
}

/// Every structural invariant of the gate's state.
fn assert_state(gate: &Gate) {
    assert!(gate.used.len() <= USED);
    for run in gate.runs.values() {
        assert!(u64::try_from(run.open.len()).unwrap_or(u64::MAX) <= gate.tick);
        for open in &run.open {
            assert!(open.seq <= run.last);
            assert!(open.seq <= gate.tick);
        }
        if run.reserved.is_some() {
            assert_eq!(run.reserved, Some(run.last));
            assert_eq!(run.open.len(), 0);
        }
        assert_eq!(run.seen_requests.len(), run.seen_order.len());
        assert!(run.seen_order.len() <= MAX_SEEN);
    }
}

/// If a permission can be shown, every rule that guards it holds.
fn assert_permission_rules(gate: &Gate, last_input: u64) {
    for (session, invocation) in gate.runs.keys() {
        for n in 0..4 {
            let id = notice(n);
            if let Some(shown) = gate.permission(&id, (session, invocation), last_input) {
                let run = gate
                    .runs
                    .get(&(session.clone(), invocation.clone()))
                    .expect("permission came from a run");
                assert_eq!(run.open.len(), 1);
                let open = run.open.first().expect("one open prompt");
                assert!(!run.conflict);
                assert_eq!(run.last, open.seq);
                assert_eq!(shown.event_seq, open.seq);
                assert_eq!(shown.tool, open.tool);
                assert_eq!(shown.summary, open.summary);
                assert_eq!(shown.truncated, open.truncated);
                assert!(last_input < open.seq);
                assert!(!gate.used.iter().any(|used| used == &id));
                assert!(!gate.other_open(session, invocation));
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct View {
    open: Vec<(String, String, String, bool, u64)>,
    used: Vec<String>,
    reserved: Option<u64>,
    conflict: bool,
    last: u64,
}

fn view(gate: &Gate) -> View {
    let run = gate.runs.get(&(SESSION.to_owned(), INVOCATION.to_owned()));
    View {
        open: run
            .map(|run| {
                run.open
                    .iter()
                    .map(|open| {
                        (
                            open.key.clone(),
                            open.tool.clone(),
                            open.summary.clone(),
                            open.truncated,
                            open.seq,
                        )
                    })
                    .collect()
            })
            .unwrap_or_default(),
        used: gate.used.iter().cloned().collect(),
        reserved: run.and_then(|run| run.reserved),
        conflict: run.is_some_and(|run| run.conflict),
        last: run.map_or(0, |run| run.last),
    }
}

#[derive(Clone, Debug)]
enum SeqChoice {
    Shown,
    Bumped,
    Zero,
}

#[derive(Clone, Debug)]
enum Op {
    Open {
        key: u8,
        request: Option<u8>,
        fresh: bool,
        truncated: bool,
        root: bool,
    },
    Close {
        key: u8,
    },
    ClearAll {
        root: bool,
    },
    Completed,
    Reminder,
    Input,
    Take {
        notice: u8,
        seq: SeqChoice,
        allow: bool,
    },
    Rollback,
    Finish,
}

fn op_strategy() -> impl Strategy<Value = Op> {
    prop_oneof![
        6 => (0u8..3, proptest::option::of(0u8..3), any::<bool>(), any::<bool>(), any::<bool>())
            .prop_map(|(key, request, fresh, truncated, root)| Op::Open {
                key,
                request,
                fresh,
                truncated,
                root,
            }),
        2 => (0u8..3).prop_map(|key| Op::Close { key }),
        1 => any::<bool>().prop_map(|root| Op::ClearAll { root }),
        1 => Just(Op::Completed),
        1 => Just(Op::Reminder),
        4 => Just(Op::Input),
        6 => (0u8..4, prop_oneof![Just(SeqChoice::Shown), Just(SeqChoice::Bumped), Just(SeqChoice::Zero)], any::<bool>())
            .prop_map(|(notice, seq, allow)| Op::Take { notice, seq, allow }),
        2 => Just(Op::Rollback),
        2 => Just(Op::Finish),
    ]
}

#[derive(Default)]
struct Model {
    gate: Gate,
    last_input: u64,
    ticket: Option<(String, u64, Ticket)>,
}

impl Model {
    // sarah-allow(large_function): model transition dispatches every abstract gate operation
    fn apply(&mut self, op: &Op) {
        match op {
            Op::Open {
                key,
                request,
                fresh,
                truncated,
                root,
            } => {
                let request_id = request.map(|n| format!("req-{n}"));
                let key = key_of(*key);
                let signal = PromptSignal::Open {
                    key: key.clone(),
                    tool: format!("tool-{key}"),
                    summary: format!("summary-{key}"),
                    truncated: Some(*truncated),
                    complete: true,
                    details: Vec::new(),
                };
                let hook = mark(
                    AgentState::WaitingPermission,
                    &signal,
                    request_id.as_deref(),
                    *root,
                    *fresh,
                );
                self.gate.on_hook(&hook);
            }
            Op::Close { key } => {
                let signal = PromptSignal::Close { key: key_of(*key) };
                let hook = mark(AgentState::Running, &signal, None, true, true);
                self.gate.on_hook(&hook);
            }
            Op::ClearAll { root } => {
                let signal = PromptSignal::ClearAll;
                let hook = mark(AgentState::Running, &signal, None, *root, true);
                self.gate.on_hook(&hook);
            }
            Op::Completed => {
                let hook = HookMark {
                    session: SESSION,
                    invocation: INVOCATION,
                    state: AgentState::Completed,
                    request_id: None,
                    root: true,
                    signal: None,
                    fresh: true,
                };
                self.gate.on_hook(&hook);
            }
            Op::Reminder => {
                let signal = PromptSignal::Reminder;
                let hook = mark(AgentState::Running, &signal, None, true, true);
                self.gate.on_hook(&hook);
            }
            Op::Input => {
                self.last_input = self.gate.next_tick();
            }
            Op::Take {
                notice: n,
                seq,
                allow,
            } => {
                let id = notice(*n);
                let shown = self.gate.permission(&id, RUN, self.last_input);
                let before = view(&self.gate);
                let event_seq = match (&seq, &shown) {
                    (SeqChoice::Shown, Some(shown)) => shown.event_seq,
                    (SeqChoice::Shown, None) => 0,
                    (SeqChoice::Bumped, Some(shown)) => {
                        if shown.event_seq == u64::MAX {
                            0
                        } else {
                            shown.event_seq.saturating_add(1)
                        }
                    }
                    (SeqChoice::Bumped, None) => 1,
                    (SeqChoice::Zero, _) => 0,
                };
                let result = self
                    .gate
                    .take(&id, RUN, (event_seq, self.last_input, *allow));
                match result {
                    Ok(ticket) => {
                        let shown = shown.expect("take succeeded without a shown prompt");
                        assert_eq!(event_seq, shown.event_seq);
                        assert!(!(*allow && shown.truncated));
                        assert!(self.gate.used.iter().any(|used| used == &id));
                        assert!(self.gate.permission(&id, RUN, self.last_input).is_none());
                        assert!(
                            self.gate
                                .take(&id, RUN, (event_seq, self.last_input, *allow))
                                .is_err()
                        );
                        self.ticket = Some((id, ticket.last(), ticket));
                    }
                    Err(Closed::Truncated) => {
                        let shown = shown.expect("truncated refusal without a shown prompt");
                        assert!(*allow && shown.truncated);
                        assert_eq!(view(&self.gate), before);
                    }
                    Err(Closed::Stale) => {
                        assert_eq!(view(&self.gate), before);
                    }
                    Err(Closed::Details) => panic!("no hash was given"),
                }
            }
            Op::Rollback => {
                if let Some((id, last, ticket)) = self.ticket.take() {
                    let restores = self
                        .gate
                        .runs
                        .get(&(SESSION.to_owned(), INVOCATION.to_owned()))
                        .is_some_and(|run| {
                            run.reserved == Some(last)
                                && run.open.is_empty()
                                && self.last_input < last
                                && !run.conflict
                        });
                    self.gate.rollback(&id, RUN, ticket);
                    if restores {
                        assert!(self.gate.permission(&id, RUN, self.last_input).is_some());
                    }
                    assert!(!self.gate.used.iter().any(|used| used == &id));
                }
            }
            Op::Finish => {
                if let Some((_, last, _)) = self.ticket.take() {
                    self.gate.finish(RUN, last);
                    assert!(!self.gate.reserved(RUN, last));
                }
            }
        }
        assert_state(&self.gate);
        assert_permission_rules(&self.gate, self.last_input);
    }
}

proptest! {
    #[test]
    fn arbitrary_sequences_preserve_gate_safety(ops in proptest::collection::vec(op_strategy(), 0..80)) {
        let mut model = Model::default();
        for op in &ops {
            model.apply(op);
        }
    }
}

#[test]
fn bounded_exhaustive_model_check_of_the_gate() {
    // Bounded model check: all event sequences up to length 4 over a small
    // abstract alphabet, each checked against the safety rules.
    let alphabet = [
        Op::Open {
            key: 0,
            request: Some(0),
            fresh: true,
            truncated: false,
            root: true,
        },
        Op::Open {
            key: 1,
            request: Some(1),
            fresh: true,
            truncated: true,
            root: true,
        },
        Op::Open {
            key: 0,
            request: Some(1),
            fresh: true,
            truncated: false,
            root: true,
        },
        Op::Close { key: 0 },
        Op::ClearAll { root: true },
        Op::Input,
        Op::Take {
            notice: 0,
            seq: SeqChoice::Shown,
            allow: true,
        },
        Op::Take {
            notice: 0,
            seq: SeqChoice::Shown,
            allow: false,
        },
    ];
    let mut sequences = 0_usize;
    let mut current = Vec::new();
    fn walk(alphabet: &[Op], depth: usize, current: &mut Vec<Op>, sequences: &mut usize) {
        let mut model = Model::default();
        for op in current.iter() {
            model.apply(op);
        }
        *sequences = sequences.saturating_add(1);
        if depth == 0 {
            return;
        }
        for op in alphabet {
            current.push(op.clone());
            walk(alphabet, depth.saturating_sub(1), current, sequences);
            current.pop();
        }
    }
    walk(&alphabet, 4, &mut current, &mut sequences);
    assert!(sequences > 4000);
}

fn bash(summary: &str) -> PromptSignal {
    PromptSignal::Open {
        key: "k".into(),
        tool: "Bash".into(),
        summary: summary.into(),
        truncated: Some(false),
        complete: true,
        details: Vec::new(),
    }
}

#[test]
fn duplicate_open_and_conflict_withhold_until_cleared_or_closed() {
    let mut gate = Gate::default();
    let signal = bash("ls");
    gate.on_hook(&mark(
        AgentState::WaitingPermission,
        &signal,
        Some("r1"),
        true,
        true,
    ));
    assert!(gate.permission("n", RUN, 0).is_some());
    // An exact duplicate changes nothing and keeps the prompt fresh.
    gate.on_hook(&mark(
        AgentState::WaitingPermission,
        &signal,
        Some("r1"),
        true,
        true,
    ));
    assert!(gate.permission("n", RUN, 0).is_some());
    // The same request ID with another summary conflicts and withholds.
    let other = bash("rm");
    gate.on_hook(&mark(
        AgentState::WaitingPermission,
        &other,
        Some("r1"),
        true,
        true,
    ));
    assert!(gate.permission("n", RUN, 0).is_none());
    // Closing the sole open prompt clears the conflict.
    let close = PromptSignal::Close { key: "k".into() };
    gate.on_hook(&mark(AgentState::Running, &close, None, true, true));
    assert!(gate.permission("n", RUN, 0).is_none());
    gate.on_hook(&mark(
        AgentState::WaitingPermission,
        &signal,
        Some("r2"),
        true,
        true,
    ));
    assert!(gate.permission("n", RUN, 0).is_some());
}

#[test]
fn root_terminal_state_clears_every_run_of_the_session() {
    let mut gate = Gate::default();
    let signal = bash("ls");
    gate.on_hook(&mark(
        AgentState::WaitingPermission,
        &signal,
        Some("r1"),
        true,
        true,
    ));
    assert!(gate.permission("n", RUN, 0).is_some());
    gate.on_hook(&HookMark {
        session: SESSION,
        invocation: INVOCATION,
        state: AgentState::Completed,
        request_id: None,
        root: true,
        signal: None,
        fresh: true,
    });
    assert!(gate.permission("n", RUN, 0).is_none());
    assert_eq!(gate.open_keys(SESSION, INVOCATION).len(), 0);
}

#[test]
fn key_map_never_sends_enter_or_always_allow() {
    for agent in ["claude", "codex"] {
        assert_eq!(key_for(agent, true), Some(&b"1"[..]));
        assert_eq!(key_for(agent, false), Some(&b"\x1b"[..]));
    }
    assert_eq!(key_for("unknown", true), None);
    assert_eq!(key_for("unknown", false), None);
    for bytes in [key_for("claude", true), key_for("claude", false)]
        .into_iter()
        .flatten()
    {
        assert!(!bytes.contains(&b'\r'));
        assert!(!bytes.contains(&b'\n'));
    }
}
