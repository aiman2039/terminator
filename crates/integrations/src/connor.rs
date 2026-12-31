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

/// JSONC without the JSON5 numbers and string escapes that the parser accepts
/// by default: an unescaped Windows path must be an error, not other text.
pub(crate) fn parse_options() -> ParseOptions {
    ParseOptions {
        allow_bare_decimal_point_numbers: false,
        allow_non_finite_numbers: false,
        allow_extended_string_escapes: false,
        ..ParseOptions::default()
    }
}

/// Drops managed hooks from the `hooks` array and, unless removing, appends
/// one entry per event. Everything else in the file stays as written.
pub(crate) fn connor_config(before: &str, argv: &[String], remove: bool) -> Result<String> {
    let source = if before.trim().is_empty() {
        "{}"
    } else {
        before
    };
    let options = parse_options();
    let root = CstRootNode::parse(source, &options)
        .or_else(|error| {
            CstRootNode::parse(&escape_managed_paths(source), &options).map_err(|_| error)
        })
        .map_err(|source| Error::Jsonc {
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

/// Older versions wrote Windows paths in managed hooks with single
/// backslashes, which made the whole file invalid. Doubles the backslashes in
/// managed `command` arrays only, so the file parses and the entries can be
/// replaced. All other text stays as written.
fn escape_managed_paths(source: &str) -> String {
    let marker = format!("\"{MARKER}\"");
    let mut fixed = String::with_capacity(source.len());
    let mut rest = source;
    while let Some(end) = rest.find(&marker) {
        let (entry, tail) = rest.split_at(end);
        let start = entry.rfind("\"command\"").unwrap_or(end);
        let (before, command) = entry.split_at(start);
        fixed.push_str(before);
        fixed.push_str(&command.replace('\\', r"\\"));
        let (marker, after) = tail.split_at(marker.len());
        fixed.push_str(marker);
        rest = after;
    }
    fixed.push_str(rest);
    fixed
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
