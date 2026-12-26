use super::super::super::harness::{Harness, id, require_first_layout, session_ids, sessions};
use super::super::dispatch::{CaptureInput, Options, capture, capture_when_with, setup, waiting};
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::{fs, path::Path};

pub(crate) fn file_close(o: &Options) -> Result<()> {
    let (h, _, shells, root) = setup("file-close")?;
    h.update_settings(|settings| {
        settings.insert("editor_mode".into(), json!("Embedded"));
        settings.insert("editor_close_timeout_secs".into(), json!(5));
    })?;
    let source = root.join("source.txt");
    fs::write(&source, "fn main() {}\n")?;
    // A native runner cannot guarantee the time between rendered clicks.
    // Rapid-repeat suppression has a separate unit regression; this fixture
    // checks that closing one clean editor preserves the shell layout.
    clean_open(&h, o)?;
    clean_close(&h, o, &shells)?;
    save_and_close(&h, o, &shells, &source)?;
    discard_and_close(&h, o, &shells, &root)?;
    cancel_dirty_close(&h, o, &shells, &root)?;
    unsaved_close_bar(&h, o, &root)?;
    h.assert_pids(&shells)
}

fn clean_open(h: &Harness, o: &Options) -> Result<()> {
    capture_when_with(
        CaptureInput {
            h,
            opts: o,
            name: "clean-file-open",
            actions: waiting(json!([{"target":"explorer-file:source.txt"}])),
            after: 6000,
        },
        |state| {
            sessions(state)
                .iter()
                .any(|s| s["kind"] == "editor" && s["lifecycle"] == "running")
        },
        |_| Ok(()),
    )?;
    let state = h.state()?;
    ensure!(
        sessions(&state)
            .iter()
            .filter(|s| s["kind"] == "editor")
            .count()
            == 1,
        "Clean open did not create exactly one editor"
    );
    Ok(())
}

fn clean_close(h: &Harness, o: &Options, shells: &[Value]) -> Result<()> {
    let close_log = capture_when_with(
        CaptureInput {
            h,
            opts: o,
            name: "clean-file-close",
            actions: waiting(json!([{"target":"workspace-close:source.txt"}])),
            after: 2600,
        },
        |state| editors_closed(state, shells),
        |_| Ok(()),
    )?;
    let state = h.state()?;
    let editors = sessions(&state)
        .iter()
        .filter(|s| s["kind"] == "editor")
        .collect::<Vec<_>>();
    ensure!(
        editors.iter().all(|editor| editor["lifecycle"] == "ended"),
        "Clean close failed: editor lifecycles {:?}; {close_log}",
        editors
            .iter()
            .map(|editor| &editor["lifecycle"])
            .collect::<Vec<_>>()
    );
    Ok(())
}

fn save_and_close(h: &Harness, o: &Options, shells: &[Value], source: &Path) -> Result<()> {
    let marker = h.root.join("fixture-dirty-source.marker");
    remove_marker(&marker)?;
    let marker_path = marker.to_string_lossy().into_owned();
    let actions = waiting(json!([
        {"target":"explorer-file:source.txt"},
        {"target":"workspace-close:source.txt","wait":{"file":{"path":marker_path}}},
        {"target":"Save and close"}
    ]));
    capture_when_with(
        CaptureInput {
            h,
            opts: o,
            name: "dirty-file-close",
            actions,
            after: 6500,
        },
        |state| {
            editors_closed(state, shells)
                && fs::read_to_string(source)
                    .is_ok_and(|text| text == "Unsaved change fn main() {}\n")
        },
        |_| {
            h.type_into_running_editor(Some("source.txt"), "Unsaved change fn main() {}", 5)?;
            fs::write(&marker, "")?;
            Ok(())
        },
    )?;
    ensure!(
        fs::read_to_string(source)? == "Unsaved change fn main() {}\n",
        "Save-and-close lost buffer"
    );
    let state = h.state()?;
    assert_editors_closed(
        &state,
        shells,
        "Editor did not close",
        "Close removed shells",
    )
}

fn discard_and_close(h: &Harness, o: &Options, shells: &[Value], root: &Path) -> Result<()> {
    let keep = root.join("keep.txt");
    fs::write(&keep, "fn keep() {}\n")?;
    let marker = h.root.join("fixture-dirty-keep.marker");
    remove_marker(&marker)?;
    let marker_path = marker.to_string_lossy().into_owned();
    let actions = waiting(json!([
        {"target":"explorer-file:keep.txt"},
        {"target":"workspace-close:keep.txt","wait":{"file":{"path":marker_path}}},
        {"target":"Discard changes"}
    ]));
    capture_when_with(
        CaptureInput {
            h,
            opts: o,
            name: "dirty-file-discard",
            actions,
            after: 5500,
        },
        |state| {
            editors_closed(state, shells)
                && fs::read_to_string(&keep).is_ok_and(|text| text == "fn keep() {}\n")
        },
        |_| {
            h.type_into_running_editor(Some("keep.txt"), "Discarded change fn keep() {}", 5)?;
            fs::write(&marker, "")?;
            Ok(())
        },
    )?;
    ensure!(
        fs::read_to_string(&keep)? == "fn keep() {}\n",
        "Discard wrote the buffer"
    );
    let state = h.state()?;
    assert_editors_closed(
        &state,
        shells,
        "Discard did not close the editor",
        "Discard close removed shells",
    )
}

fn cancel_dirty_close(h: &Harness, o: &Options, shells: &[Value], root: &Path) -> Result<()> {
    let file = root.join("cancel.txt");
    fs::write(&file, "fn cancel() {}\n")?;
    let marker = h.root.join("fixture-dirty-cancel.marker");
    remove_marker(&marker)?;
    let marker_path = marker.to_string_lossy().into_owned();
    let actions = waiting(json!([
        {"target":"explorer-file:cancel.txt"},
        {"target":"workspace-close:cancel.txt","wait":{"file":{"path":marker_path}}},
        {"target":"Cancel"},
        {"target":"workspace-close:cancel.txt","wait":{"absent":["Save and close"],"file":{"path":marker_path},"settle_ms":200}},
        {"target":"Discard changes"}
    ]));
    capture_when_with(
        CaptureInput {
            h,
            opts: o,
            name: "dirty-file-cancel",
            actions,
            after: 5500,
        },
        |state| {
            editors_closed(state, shells)
                && fs::read_to_string(&file).is_ok_and(|text| text == "fn cancel() {}\n")
        },
        |_| {
            h.type_into_running_editor(Some("cancel.txt"), "Cancelled change fn cancel() {}", 5)?;
            fs::write(&marker, "")?;
            Ok(())
        },
    )?;
    ensure!(
        fs::read_to_string(&file)? == "fn cancel() {}\n",
        "Cancel wrote the buffer"
    );
    let state = h.state()?;
    assert_editors_closed(
        &state,
        shells,
        "Cancel and Discard did not close the editor",
        "Cancel and Discard removed shells",
    )
}

fn unsaved_close_bar(h: &Harness, o: &Options, root: &Path) -> Result<()> {
    let bar = root.join("bar.txt");
    fs::write(&bar, "fn bar() {}\n")?;
    let marker = h.root.join("fixture-dirty-bar.marker");
    remove_marker(&marker)?;
    let marker_path = marker.to_string_lossy().into_owned();
    let mut actions = waiting(json!([
        {"target":"explorer-file:bar.txt"},
        {"target":"workspace-close:bar.txt","wait":{"file":{"path":marker_path}}}
    ]));
    actions.as_array_mut().unwrap().push(json!({
        "target":"fixture-bar-done","check":true,"capture":true,
        "wait":{"present":["Save and close"],"settle_ms":200}
    }));
    capture(
        CaptureInput {
            h,
            opts: o,
            name: "unsaved-close-bar",
            actions,
            after: 4500,
        },
        |_| {
            h.type_into_running_editor(Some("bar.txt"), "Bar change fn bar() {}", 5)?;
            fs::write(&marker, "")?;
            Ok(())
        },
    )?;
    ensure!(
        fs::read_to_string(&bar)? == "fn bar() {}\n",
        "Bar capture wrote the buffer"
    );
    Ok(())
}

fn remove_marker(marker: &Path) -> Result<()> {
    if marker.exists() {
        fs::remove_file(marker)?;
    }
    Ok(())
}

fn editors_closed(state: &Value, shells: &[Value]) -> bool {
    sessions(state)
        .iter()
        .all(|s| s["kind"] != "editor" || s["lifecycle"] == "ended")
        && shell_layout_restored(state, shells)
}

fn shell_layout_restored(state: &Value, shells: &[Value]) -> bool {
    let mut actual = require_first_layout(state)
        .map(session_ids)
        .unwrap_or_default();
    actual.sort();
    let mut expected: Vec<String> = shells.iter().map(|s| id(s).to_owned()).collect();
    expected.sort();
    actual == expected
}

/// Every editor ended and the six shell panes remain in the first layout.
fn assert_editors_closed(
    state: &Value,
    shells: &[Value],
    editor_message: &str,
    shells_message: &str,
) -> Result<()> {
    ensure!(
        sessions(state)
            .iter()
            .filter(|s| s["kind"] == "editor")
            .all(|s| s["lifecycle"] == "ended"),
        "{editor_message}"
    );
    ensure!(shell_layout_restored(state, shells), "{shells_message}");
    Ok(())
}
