//! Connor user hooks (`~/.connor/settings.jsonc`). Connor runs a hook's
//! `command` argv without a shell, from the repo root, with the event as JSON
//! on stdin. The settings file is JSONC, so edits keep its comments and
//! unrelated keys.
use super::*;
use jsonc_parser::ParseOptions;
use jsonc_parser::cst::{CstArray, CstInputValue, CstRootNode};

/// Connor hook events, in Connor's snake_case names.
const EVENTS: [&str; 9] = [
    "session_start",
    "user_prompt_submit",
    "pre_tool",
    "post_tool",
    "turn_end",
    "permission_request",
    "notification",
    "session_end",
    "pre_compact",
];

/// Drops managed hooks from the `hooks` array and, unless removing, appends
/// one entry per event. Everything else in the file stays as written.
pub(crate) fn connor_config(before: &str, argv: &[String], remove: bool) -> Result<String> {
    let source = if before.trim().is_empty() {
        "{}"
    } else {
        before
    };
    let root =
        CstRootNode::parse(source, &ParseOptions::default()).map_err(|source| Error::Jsonc {
            context: "Connor settings are invalid JSONC; left untouched",
            source,
        })?;
    let object = root
        .object_value_or_create()
        .ok_or(Error::ConnorNotObject)?;
    let Some(hooks) = object.array_value("hooks") else {
        if object.get("hooks").is_some() {
            return Err(Error::ConnorHooksNotArray);
        }
        if remove {
            return Ok(before.to_owned());
        }
        let hooks = object
            .array_value_or_create("hooks")
            .ok_or(Error::ConnorHooksNotArray)?;
        add_hooks(&hooks, argv);
        return Ok(finish(&root));
    };
    let mut removed = false;
    for element in hooks.elements() {
        if element.to_string().contains(MARKER) {
            element.remove();
            removed = true;
        }
    }
    if remove {
        if !removed {
            return Ok(before.to_owned());
        }
        return Ok(finish(&root));
    }
    add_hooks(&hooks, argv);
    Ok(finish(&root))
}

fn add_hooks(hooks: &CstArray, argv: &[String]) {
    hooks.ensure_multiline();
    for event in EVENTS {
        let value = CstInputValue::Object(vec![
            ("event".to_owned(), CstInputValue::from(event)),
            (
                "command".to_owned(),
                CstInputValue::Array(
                    argv.iter()
                        .map(|arg| CstInputValue::from(arg.as_str()))
                        .collect(),
                ),
            ),
        ]);
        hooks.append(value);
    }
}

fn finish(root: &CstRootNode) -> String {
    let mut text = root.to_string();
    if !text.ends_with('\n') {
        text.push('\n');
    }
    text
}
