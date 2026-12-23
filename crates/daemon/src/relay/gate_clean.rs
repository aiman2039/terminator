//! Cleans what a hook helper says about a prompt before the gate keeps it.
use terminator_core::remote_relay::{PromptSignal, prompt};
use terminator_relay_proto::permission;

/// Cleans and bounds a prompt signal from any hook helper. Missing
/// `truncated` or `complete` means an older helper that did not prove
/// sanitization, truncation or that no input field is hidden: the summary is
/// untrusted for Allow. Any change made here is
/// also marked truncated, and so are an empty summary (the phone would show
/// only a tool name) and a menu: every iPhone app version then turns Allow
/// off and keeps Deny. Full details stay only when they need no change.
pub(super) fn sanitize_signal(signal: &PromptSignal) -> PromptSignal {
    match signal {
        PromptSignal::Open {
            key,
            tool,
            summary,
            truncated,
            complete,
            details,
        } => {
            let (clean_key, key_cut) = clean_key(key);
            let (clean_tool, tool_cut) = prompt::one_line(tool, prompt::MAX_TOOL);
            let (clean_summary, summary_cut) = prompt::one_line(summary, prompt::MAX_SUMMARY);
            let no_allow = key_cut || tool_cut || clean_tool != *tool || is_menu(&clean_tool);
            let cut = no_allow
                || truncated.unwrap_or(true)
                || !complete
                || summary_cut
                || clean_summary != *summary
                || clean_summary.is_empty();
            let details = if no_allow || !permission::showable(tool, details) {
                Vec::new()
            } else {
                details.clone()
            };
            PromptSignal::Open {
                key: clean_key,
                tool: clean_tool,
                summary: clean_summary,
                truncated: Some(cut),
                complete: !cut,
                details,
            }
        }
        PromptSignal::Close { key } => PromptSignal::Close {
            key: clean_key(key).0,
        },
        PromptSignal::ClearAll => PromptSignal::ClearAll,
        PromptSignal::Reminder => PromptSignal::Reminder,
    }
}

/// Tools whose prompt is a question or a menu, where the first option is not
/// "allow once" (a plan's first option can turn on auto-accept, and Codex's
/// `request_permissions` grants for the whole turn).
fn is_menu(tool: &str) -> bool {
    let name: String = tool
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    [
        "exitplanmode",
        "enterplanmode",
        "askuser",
        "requestuserinput",
        "requestpermissions",
    ]
    .iter()
    .any(|menu| name.contains(menu))
}

fn clean_key(key: &str) -> (String, bool) {
    let clean: String = key
        .chars()
        .filter(|c| !c.is_control() && !terminator_relay_proto::text::is_invisible(*c))
        .take(64)
        .collect();
    let cut = clean != key;
    (clean, cut)
}
