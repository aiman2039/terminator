//! Files of a Codex `apply_patch` text:
//! `*** Begin Patch`, then per file `*** Add File: P`, `*** Update File: P`
//! (optionally `*** Move to: Q`) or `*** Delete File: P` and its lines.

/// `(path, lines)` per file of `patch`, in order. Unknown lines outside a
/// file are ignored.
pub(super) fn files(patch: &str) -> Vec<(String, String)> {
    let mut files: Vec<(String, String)> = Vec::new();
    for line in patch.lines() {
        let line = line.trim_end_matches('\r');
        if let Some(header) = line.strip_prefix("*** ") {
            header_line(header, &mut files);
            continue;
        }
        if let Some((_, lines)) = files.last_mut() {
            lines.push_str(line);
            lines.push('\n');
        }
    }
    files
}

fn header_line(header: &str, files: &mut Vec<(String, String)>) {
    for (prefix, mark) in [
        ("Add File: ", ""),
        ("Update File: ", ""),
        ("Delete File: ", "(deleted)\n"),
    ] {
        if let Some(path) = header.strip_prefix(prefix) {
            files.push((path.trim().to_owned(), mark.to_owned()));
            return;
        }
    }
    if let Some(path) = header.strip_prefix("Move to: ")
        && let Some((old, lines)) = files.last_mut()
    {
        lines.insert_str(0, &format!("(moved from {old})\n"));
        path.trim().clone_into(old);
    }
}
