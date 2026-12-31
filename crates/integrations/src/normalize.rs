use super::*;
use terminator_core::remote_relay::{PromptSignal, prompt};

fn first_str<'a>(payload: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter().find_map(|key| {
        if key.starts_with('/') {
            payload.pointer(key).and_then(Value::as_str)
        } else {
            payload.get(*key).and_then(Value::as_str)
        }
    })
}

fn question_tool(tool: &str) -> bool {
    tool.contains("askuser") || tool.contains("ask_user") || tool.contains("request_user_input")
}

fn pre_tool_state(tool: &str) -> AgentState {
    if question_tool(tool) {
        AgentState::WaitingInput
    } else {
        AgentState::Running
    }
}

/// A pending call that needs approval. Connor sends `permission_request` for
/// its `ask_user` question too, which waits for input, not permission.
fn permission_state(tool: &str) -> AgentState {
    if question_tool(tool) {
        AgentState::WaitingInput
    } else {
        AgentState::WaitingPermission
    }
}

fn notification_state(payload: &Value) -> Option<AgentState> {
    match first_str(payload, &["notification_type", "notificationType"]) {
        // Gemini CLI reports a tool approval as `ToolPermission`.
        Some("permission_prompt" | "ToolPermission") => return Some(AgentState::WaitingPermission),
        Some("elicitation_dialog") => return Some(AgentState::WaitingInput),
        Some("idle_prompt") => return Some(AgentState::Completed),
        _ => {}
    }
    match first_str(payload, &["reason"]) {
        Some("question") => Some(AgentState::WaitingInput),
        Some("permission" | "turn_gate") => Some(AgentState::WaitingPermission),
        _ => None,
    }
}

fn session_status_state(payload: &Value) -> Option<AgentState> {
    match first_str(payload, &["/properties/status/type", "/data/status/type"]) {
        Some("busy" | "retry") => Some(AgentState::Running),
        Some("idle") => Some(AgentState::Completed),
        _ => None,
    }
}

fn cursor_stop_state(payload: &Value) -> AgentState {
    match first_str(payload, &["status"]) {
        Some("error") => AgentState::Failed,
        Some("aborted") => AgentState::Unknown,
        _ => AgentState::Completed,
    }
}

fn cursor_session_end_state(payload: &Value) -> AgentState {
    // Cursor CLI can report only sessionStart/sessionEnd, with no stop event.
    // The reason describes the outcome; closing a window is not completion.
    match first_str(payload, &["reason"]) {
        Some("completed") => AgentState::Completed,
        Some("error") => AgentState::Failed,
        Some("aborted") => AgentState::Unknown,
        _ => AgentState::Stopped,
    }
}

/// True when `cwd` is not the folder this helper runs in. Codex starts hooks
/// in the folder of the turn and reports the folder of the command in `cwd`,
/// so a difference is a changed working folder that the phone must show.
fn other_folder(cwd: &str) -> bool {
    let Ok(own) = std::env::current_dir() else {
        return true;
    };
    let cwd = std::path::Path::new(cwd);
    let real = |path: &std::path::Path| path.canonicalize().ok();
    own != cwd && (real(cwd).is_none() || real(&own) != real(cwd))
}

/// What a hook says about permission prompts (`permission-reply-v1`). The
/// key, summary and details are made here, in the hook helper: any other
/// tool input never reaches the daemon.
fn prompt_signal(name: &str, payload: &Value) -> Option<PromptSignal> {
    let tool = first_str(payload, &["tool_name", "toolName", "/tool/name"]).unwrap_or("");
    let input = payload
        .get("tool_input")
        .or_else(|| payload.get("toolInput"))
        .or_else(|| payload.pointer("/tool/input"))
        .unwrap_or(&Value::Null);
    let key = || prompt::tool_key(tool, input);
    match name {
        "PermissionRequest" | "permission_request" => {
            if question_tool(&tool.to_lowercase()) {
                return None;
            }
            let (shown, _) = prompt::one_line(tool, prompt::MAX_TOOL);
            let folder = first_str(payload, &["cwd"]).filter(|cwd| other_folder(cwd));
            let (summary, complete) = prompt::tool_summary(tool, input, folder);
            // A cut or cleaned tool name is not the name the agent runs.
            let complete = complete && shown == tool;
            let details = if shown == tool {
                prompt::tool_details(tool, input, folder)
            } else {
                Vec::new()
            };
            Some(PromptSignal::Open {
                key: key(),
                tool: shown,
                summary,
                // An older daemon reads only `truncated`.
                truncated: Some(!complete),
                complete,
                details,
            })
        }
        "PostToolUse" | "PostToolUseFailure" | "postToolUse" | "postToolUseFailure"
        | "post_tool" => Some(PromptSignal::Close { key: key() }),
        "Stop"
        | "StopFailure"
        | "UserPromptSubmit"
        | "Interrupt"
        | "session.execution.interrupted"
        | "SessionEnd"
        | "turn_end"
        | "user_prompt_submit"
        | "session_end" => Some(PromptSignal::ClearAll),
        "Notification" | "notification"
            if notification_state(payload) == Some(AgentState::WaitingPermission) =>
        {
            Some(PromptSignal::Reminder)
        }
        _ => None,
    }
}

struct HookStateInput<'a> {
    kind: &'a str,
    name: &'a str,
    payload: &'a Value,
    tool: &'a str,
}

fn hook_state(input: HookStateInput<'_>) -> Option<AgentState> {
    let HookStateInput {
        kind,
        name,
        payload,
        tool,
    } = input;
    match name {
        "SessionStart" | "session.created" | "sessionStart" | "session_start" => {
            Some(AgentState::Unknown)
        }
        "UserPromptSubmit"
        | "PostToolUse"
        | "PostToolUseFailure"
        | "BeforeAgent"
        | "AfterTool"
        | "beforeSubmitPrompt"
        | "postToolUse"
        | "postToolUseFailure"
        | "user_prompt_submit"
        | "post_tool"
        | "pre_compact"
        | "afterAgentResponse"
        | "permission.replied"
        | "permission.v2.replied"
        | "question.replied"
        | "question.rejected"
        | "question.cancelled"
        | "question.v2.replied"
        | "question.v2.rejected"
        | "question.v2.cancelled"
        | "form.replied"
        | "form.cancelled"
        | "session.execution.started" => Some(AgentState::Running),
        "PreToolUse" | "pre_tool" => Some(pre_tool_state(tool)),
        "PermissionRequest" | "permission.asked" | "permission.v2.asked" | "permission_request" => {
            Some(permission_state(tool))
        }
        "question.asked" | "question.v2.asked" | "form.created" => Some(AgentState::WaitingInput),
        "Stop"
        | "session.idle"
        | "session.execution.succeeded"
        | "agent-turn-complete"
        | "SubagentStop"
        | "AfterAgent"
        | "turn_end" => Some(AgentState::Completed),
        "stop" => Some(cursor_stop_state(payload)),
        "SubagentStart" => Some(AgentState::Running),
        "StopFailure" | "session.error" | "session.execution.failed" => Some(AgentState::Failed),
        "sessionEnd" if kind == "cursor" => Some(cursor_session_end_state(payload)),
        "SessionEnd" | "session.deleted" | "sessionEnd" | "session_end" => {
            Some(AgentState::Stopped)
        }
        "Interrupt" | "session.execution.interrupted" => Some(AgentState::Unknown),
        "Notification" | "notification" => notification_state(payload),
        "session.status" => session_status_state(payload),
        _ => None,
    }
}

/// The agent CLI's own command that resumes conversation `provider`, if
/// the agent has one.
pub fn resume_for(kind: &str, provider: &str) -> Option<Resume> {
    if kind == "copilot" {
        // The documented form; the session ID is optional after `--resume`.
        return Some(Resume {
            program: "copilot".into(),
            args: vec![format!("--resume={provider}")],
        });
    }
    if kind == "connor" {
        // `connor chat --resume <thread>` takes the thread ID.
        return Some(Resume {
            program: "connor".into(),
            args: vec!["chat".into(), "--resume".into(), provider.into()],
        });
    }
    let (program, arg) = match kind {
        "claude" => ("claude", "--resume"),
        "codex" => ("codex", "resume"),
        "opencode" => ("opencode", "--session"),
        "muse" => ("muse", "resume"),
        "grok" => ("grok", "--resume"),
        "cursor" => ("cursor-agent", "--resume"),
        "gemini" => ("gemini", "--resume"),
        "droid" => ("droid", "--resume"),
        "qwen" => ("qwen", "--resume"),
        _ => return None,
    };
    Some(Resume {
        program: program.into(),
        args: vec![arg.into(), provider.into()],
    })
}

/// Payload keys naming the provider's own session, in lookup order.
const PROVIDER_SESSION_KEYS: &[&str] = &[
    "session_id",
    "sessionId",
    "conversation_id",
    "conversationId",
    "thread-id",
    "threadId",
    "sessionID",
    "/properties/sessionID",
    "/properties/info/id",
    "/properties/form/sessionID",
    "/properties/form/sessionId",
    "/data/sessionID",
    "/data/info/id",
    "/data/form/sessionID",
    "/data/form/sessionId",
];

/// Payload keys carrying a human-readable summary, in lookup order.
const SUMMARY_KEYS: &[&str] = &[
    "message",
    "last_assistant_message",
    "last-assistant-message",
    "lastAssistantMessage",
    "lastMessage",
];

/// Payload keys identifying the pending request, in lookup order.
const REQUEST_KEYS: &[&str] = &[
    "tool_use_id",
    "toolUseId",
    "request_id",
    "requestId",
    "/properties/id",
    "/properties/requestID",
    "/properties/form/id",
    "/properties/form/requestID",
    "/data/id",
    "/data/requestID",
    "/data/form/id",
    "/data/form/requestID",
    "/tool/id",
];

pub struct NormalizeInput<'a> {
    pub kind: &'a str,
    pub session: &'a str,
    pub parent: &'a str,
    pub payload: &'a Value,
}

/// One agent run: the agent kind, its process and its own session.
fn invocation_id(kind: &str, parent: &str, payload: &Value, provider: &str) -> String {
    let process = first_str(payload, &["terminator_invocation"]).unwrap_or(parent);
    format!("{kind}:{process}:{provider}")
}

/// A usage-only event (`Request::HookUsage`) from what an agent wrote about
/// itself outside a hook, such as Claude Code's status-line input. It names
/// the same agent run as [`normalize`] does for that agent's hooks. The
/// daemon reads only `usage` from it; its state is a placeholder. `None`
/// without the agent's own session ID or without usage.
#[must_use]
pub fn usage_event(
    input: NormalizeInput<'_>,
    usage: Option<terminator_core::agent_workflow::AgentUsage>,
) -> Option<HookEvent> {
    let NormalizeInput {
        kind,
        session,
        parent,
        payload,
    } = input;
    let usage = usage.filter(|usage| !usage.is_empty())?;
    let provider = first_str(payload, PROVIDER_SESSION_KEYS)?;
    Some(HookEvent {
        protocol_version: PROTOCOL_VERSION,
        event_id: id(),
        terminal_session_id: session.into(),
        agent_invocation_id: invocation_id(kind, parent, payload, provider),
        agent_kind: kind.into(),
        provider_session_id: Some(provider.into()),
        state: AgentState::Unknown,
        request_id: None,
        sequence: None,
        summary: String::new(),
        details: String::new(),
        resume: None,
        process: None,
        usage: Some(usage),
        prompt: None,
        idle_reminder: false,
        parent_invocation_id: None,
        subagent_name: None,
        subagent_id: None,
        turn_id: None,
        question_resolved: false,
        notification_only: false,
        subagent_start: false,
    })
}

// sarah-allow(large_function): one normalizer covers every agent hook kind
pub fn normalize(input: NormalizeInput<'_>) -> Result<Option<HookEvent>> {
    let NormalizeInput {
        kind,
        session,
        parent,
        payload,
    } = input;
    let provider = first_str(payload, PROVIDER_SESSION_KEYS);
    let name = first_str(
        payload,
        &["hook_event_name", "type", "hookEventName", "event"],
    )
    .unwrap_or("");
    let tool = first_str(payload, &["tool_name", "toolName", "/tool/name"])
        .unwrap_or("")
        .to_lowercase();
    let Some(state) = hook_state(HookStateInput {
        kind,
        name,
        payload,
        tool: &tool,
    }) else {
        return Ok(None);
    };
    let Some(provider) = provider else {
        return Ok(None);
    };
    let root_invocation = invocation_id(kind, parent, payload, provider);
    let subagent_id: Option<String> = first_str(payload, &["agent_id", "agentId"])
        .map(|id| {
            id.chars()
                .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
                .take(128)
                .collect::<String>()
        })
        .filter(|id| !id.is_empty());
    let subagent_name: Option<String> = first_str(
        payload,
        &["agent_type", "agentType", "agent_name", "agentName"],
    )
    .map(|name| {
        name.chars()
            .filter(|c| !c.is_control())
            .take(128)
            .collect::<String>()
    })
    .filter(|name| !name.is_empty());
    let parent_invocation_id = subagent_id.as_ref().map(|_| root_invocation.clone());
    let turn_id = first_str(payload, &["turn_id", "turnId"])
        .map(|id| {
            id.chars()
                .filter(|c| !c.is_control())
                .take(128)
                .collect::<String>()
        })
        .filter(|id| !id.is_empty());
    let idle_reminder = matches!(name, "Notification" | "notification")
        && first_str(payload, &["notification_type", "notificationType"]) == Some("idle_prompt");
    let question_resolved = matches!(
        name,
        "question.replied"
            | "question.rejected"
            | "question.cancelled"
            | "question.v2.replied"
            | "question.v2.rejected"
            | "question.v2.cancelled"
            | "form.replied"
            | "form.cancelled"
    );
    let summary = first_str(payload, SUMMARY_KEYS)
        .unwrap_or(state.label())
        .chars()
        .take(1000)
        .collect();
    // Deliberately omit tool input, prompts, transcripts and credentials from details.
    let details = format!("Agent: {kind}\nEvent: {name}\nSession: {provider}");
    let request = first_str(payload, REQUEST_KEYS).map(str::to_owned);
    Ok(Some(HookEvent {
        protocol_version: PROTOCOL_VERSION,
        event_id: first_str(payload, &["terminator_event"]).map_or_else(id, str::to_owned),
        terminal_session_id: session.into(),
        agent_invocation_id: root_invocation,
        agent_kind: kind.into(),
        provider_session_id: Some(provider.into()),
        state,
        request_id: request,
        sequence: payload.get("terminator_sequence").and_then(Value::as_u64),
        summary,
        details,
        resume: if parent_invocation_id.is_some() {
            None
        } else {
            resume_for(kind, provider)
        },
        // The hook helper attaches ancestor process identity after
        // normalization; the normalizer itself never inspects processes.
        process: None,
        // What the agent reports about itself: Claude Code (`model` on
        // SessionStart, `permission_mode`), Codex (`model`,
        // `permission_mode`) and Factory Droid (`permission_mode`).
        usage: terminator_core::agent_workflow::AgentUsage::new(
            first_str(payload, &["model"]),
            first_str(payload, &["permission_mode"]),
        ),
        prompt: prompt_signal(name, payload),
        idle_reminder,
        parent_invocation_id,
        subagent_name,
        subagent_id,
        turn_id,
        question_resolved,
        notification_only: matches!(name, "Notification" | "notification"),
        subagent_start: name == "SubagentStart",
    }))
}
