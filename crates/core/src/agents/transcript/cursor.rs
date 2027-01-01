//! Cursor CLI conversation store (`store.db`): a SQLite file of
//! content-addressed blobs. The `meta` row `0` is hex JSON whose
//! `latestRootBlobId` names the root blob; that blob is protobuf whose
//! repeated field 1 lists the message blobs in order, each a JSON message in
//! the Anthropic shape with `tool-call` and `tool-result` blocks. Unknown or
//! malformed blobs are skipped; nothing is written.
use super::{
    MESSAGE_BYTES, Tool, Transcript, Turn, cap, input_preview, input_summary, query, result_text,
};
use rusqlite::{Connection, OpenFlags, OptionalExtension, types::Value as SqlValue};
use serde_json::Value;
use std::path::Path;
use std::time::Duration;

/// Blob references read at most from one root.
const MAX_REFS: usize = 4096;
/// Bytes of blobs read at most from one store.
const MAX_BYTES: usize = 8 * 1024 * 1024;
/// Bytes of one blob read at most; a longer one is skipped.
const MAX_BLOB_BYTES: usize = 1024 * 1024;
/// How long a read waits for the CLI's own write to end.
const BUSY: Duration = Duration::from_millis(200);
/// Protobuf field tag of the root's message list (field 1, bytes).
const ROOT_FIELD: u8 = 0x0a;

/// The root blob id of the store and its turns. An empty id and transcript
/// when the conversation has no messages yet.
pub(super) fn read(path: &Path, stop: &dyn Fn() -> bool) -> std::io::Result<(String, Transcript)> {
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(failed)?;
    let _ = conn.busy_timeout(BUSY);
    let Some(root_id) = root_id(&conn)? else {
        return Ok((String::new(), Transcript::default()));
    };
    let Some(root) = blob(&conn, &root_id)? else {
        return Ok((root_id, Transcript::default()));
    };
    let ids = root_refs(&root);
    let mut blobs = Vec::new();
    let mut bytes = 0usize;
    for id in ids.iter().rev() {
        if stop() || bytes >= MAX_BYTES {
            break;
        }
        let Some(data) = blob(&conn, id)? else {
            continue;
        };
        if data.len() > MAX_BLOB_BYTES || bytes.saturating_add(data.len()) > MAX_BYTES {
            break;
        }
        bytes = bytes.saturating_add(data.len());
        blobs.push(data);
    }
    blobs.reverse();
    let mut transcript = Transcript::default();
    for data in &blobs {
        if stop() {
            break;
        }
        if let Ok(value) = serde_json::from_slice::<Value>(data) {
            record(&value, &mut transcript);
        }
    }
    Ok((root_id, transcript))
}

fn failed(error: rusqlite::Error) -> std::io::Error {
    std::io::Error::other(error.to_string())
}

/// The hex `latestRootBlobId` of the store's metadata.
fn root_id(conn: &Connection) -> std::io::Result<Option<String>> {
    let value: Option<SqlValue> = conn
        .query_row("SELECT value FROM meta WHERE key = '0'", [], |row| {
            row.get(0)
        })
        .optional()
        .map_err(failed)?;
    let Some(value) = value else {
        return Ok(None);
    };
    let bytes = match value {
        SqlValue::Text(text) => decode_hex(text.as_bytes()),
        SqlValue::Blob(blob) => decode_hex(&blob),
        _ => None,
    };
    let Some(bytes) = bytes else {
        return Ok(None);
    };
    let Ok(Value::Object(meta)) = serde_json::from_slice::<Value>(&bytes) else {
        return Ok(None);
    };
    let id = meta
        .get("latestRootBlobId")
        .and_then(Value::as_str)
        .map(str::to_owned);
    Ok(id.filter(|id| id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit())))
}

fn blob(conn: &Connection, id: &str) -> std::io::Result<Option<Vec<u8>>> {
    conn.query_row("SELECT data FROM blobs WHERE id = ?1", [id], |row| {
        row.get::<_, Vec<u8>>(0)
    })
    .optional()
    .map_err(failed)
}

/// The blob ids the root lists in field 1, until another field or a
/// malformed length.
fn root_refs(root: &[u8]) -> Vec<String> {
    let mut ids = Vec::new();
    let mut at = 0usize;
    while let Some(&tag) = root.get(at) {
        if ids.len() >= MAX_REFS || tag != ROOT_FIELD {
            break;
        }
        let Some((len, next)) = varint(root, at.saturating_add(1)) else {
            break;
        };
        let end = next.saturating_add(len);
        if end > root.len() {
            break;
        }
        if len == 32
            && let Some(bytes) = root.get(next..end)
        {
            ids.push(hex(bytes));
        }
        at = end;
    }
    ids
}

/// A protobuf varint at `at`: its value and the offset after it.
fn varint(bytes: &[u8], mut at: usize) -> Option<(usize, usize)> {
    let mut value = 0usize;
    let mut shift = 0u32;
    while let Some(&byte) = bytes.get(at) {
        if shift >= 64 {
            return None;
        }
        at = at.saturating_add(1);
        value |= usize::from(byte & 0x7f).checked_shl(shift)?;
        if byte & 0x80 == 0 {
            return Some((value, at));
        }
        shift = shift.saturating_add(7);
    }
    None
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(bytes.len().saturating_mul(2));
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

fn decode_hex(bytes: &[u8]) -> Option<Vec<u8>> {
    let (pairs, rest) = bytes.as_chunks::<2>();
    if !rest.is_empty() {
        return None;
    }
    pairs
        .iter()
        .map(|pair| {
            let high = hex_digit(*pair.first()?)?;
            let low = hex_digit(*pair.get(1)?)?;
            Some(high.checked_shl(4)? | low)
        })
        .collect()
}

fn hex_digit(byte: u8) -> Option<u8> {
    Some(match byte {
        b'0'..=b'9' => byte.saturating_sub(b'0'),
        b'a'..=b'f' => byte.saturating_sub(b'a').saturating_add(10),
        b'A'..=b'F' => byte.saturating_sub(b'A').saturating_add(10),
        _ => return None,
    })
}

/// One message blob: `user`, `assistant` or `tool`.
fn record(value: &Value, out: &mut Transcript) {
    let content = value.get("content").unwrap_or(&Value::Null);
    match value.get("role").and_then(Value::as_str) {
        Some("user") => user(content, out),
        Some("assistant") => blocks(content, out, assistant_block),
        Some("tool") => blocks(content, out, tool_block),
        _ => {}
    }
}

fn user(content: &Value, out: &mut Transcript) {
    match content {
        Value::String(text) => typed(text, out),
        Value::Array(blocks) => {
            for block in blocks {
                if let Some(text) = block.get("text").and_then(Value::as_str) {
                    typed(text, out);
                }
            }
        }
        _ => {}
    }
}

fn blocks(content: &Value, out: &mut Transcript, one: fn(&Value, &mut Transcript)) {
    if let Value::Array(blocks) = content {
        for block in blocks {
            one(block, out);
        }
    }
}

fn assistant_block(block: &Value, out: &mut Transcript) {
    match block.get("type").and_then(Value::as_str) {
        Some("text") => note(block, out, Turn::Assistant),
        Some("reasoning") => note(block, out, Turn::Thinking),
        Some("tool-call") => {
            let input = block.get("args").unwrap_or(&Value::Null);
            out.call(
                block.get("toolCallId").and_then(Value::as_str),
                Tool {
                    name: block
                        .get("toolName")
                        .and_then(Value::as_str)
                        .filter(|name| !name.is_empty())
                        .unwrap_or("tool")
                        .to_owned(),
                    summary: input_summary(input),
                    input_preview: input_preview(input),
                    ..Tool::default()
                },
            );
        }
        _ => {}
    }
}

fn note(block: &Value, out: &mut Transcript, turn: fn(String) -> Turn) {
    if let Some(text) = block
        .get("text")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
    {
        out.push(turn(cap(text, MESSAGE_BYTES)));
    }
}

fn tool_block(block: &Value, out: &mut Transcript) {
    if block.get("type").and_then(Value::as_str) != Some("tool-result") {
        return;
    }
    let Some(id) = block.get("toolCallId").and_then(Value::as_str) else {
        return;
    };
    let result = block
        .get("result")
        .or_else(|| block.get("experimental_content"))
        .unwrap_or(&Value::Null);
    let text = result_text(result);
    let error = block
        .get("isError")
        .or_else(|| block.get("is_error"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    out.result(id, &text, error);
}

fn typed(text: &str, out: &mut Transcript) {
    if let Some(text) = query(text) {
        out.push(Turn::User(text));
    }
}
