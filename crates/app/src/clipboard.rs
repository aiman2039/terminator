//! Image-only clipboard pastes are saved on the worker, never during rendering.
use anyhow::{Context, Result, ensure};
use std::path::Path;

/// A secret copied to the general clipboard on macOS, with the pasteboard
/// change count it was written at. Clearing is allowed only while the count
/// still matches, so a later user copy is never destroyed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct SecretClipboard {
    #[cfg(target_os = "macos")]
    change_count: isize,
}

#[cfg(target_os = "macos")]
const CONCEALED_TYPE: &str = "org.nspasteboard.ConcealedType";
#[cfg(target_os = "macos")]
const TRANSIENT_TYPE: &str = "org.nspasteboard.TransientType";
/// The value of `NSPasteboardTypeString`; avoids an unsafe extern static.
#[cfg(target_os = "macos")]
const STRING_TYPE: &str = "public.utf8-plain-text";

/// Writes `text` to the macOS pasteboard with the community concealed and
/// transient marker types. Other platforms return `None` and use the normal
/// egui copy path.
#[cfg(target_os = "macos")]
pub(crate) fn copy_secret(text: &str) -> Option<SecretClipboard> {
    let pasteboard = objc2_app_kit::NSPasteboard::generalPasteboard();
    write_secret_to(&pasteboard, text).map(|change_count| SecretClipboard { change_count })
}

/// Clears the macOS pasteboard only while its change count still matches
/// the secret write. Returns true when it cleared.
#[cfg(target_os = "macos")]
pub(crate) fn clear_secret_if_unchanged(lease: SecretClipboard) -> bool {
    let pasteboard = objc2_app_kit::NSPasteboard::generalPasteboard();
    clear_secret_in(&pasteboard, lease.change_count)
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn clear_secret_if_unchanged(_lease: SecretClipboard) -> bool {
    false
}

#[cfg(target_os = "macos")]
fn write_secret_to(pasteboard: &objc2_app_kit::NSPasteboard, text: &str) -> Option<isize> {
    use objc2::rc::Retained;
    use objc2::runtime::ProtocolObject;
    use objc2_app_kit::{NSPasteboardItem, NSPasteboardWriting};
    use objc2_foundation::{NSArray, NSData, NSString};

    let item = NSPasteboardItem::new();
    let string = NSString::from_str(text);
    let string_type = NSString::from_str(STRING_TYPE);
    if !item.setString_forType(&string, &string_type) {
        return None;
    }
    let empty = NSData::new();
    for marker in [CONCEALED_TYPE, TRANSIENT_TYPE] {
        let kind = NSString::from_str(marker);
        if !item.setData_forType(&empty, &kind) {
            return None;
        }
    }
    let writer: Retained<ProtocolObject<dyn NSPasteboardWriting>> =
        ProtocolObject::from_retained(item);
    let objects = NSArray::from_retained_slice(&[writer]);
    pasteboard.clearContents();
    pasteboard
        .writeObjects(&objects)
        .then(|| pasteboard.changeCount())
}

#[cfg(target_os = "macos")]
fn clear_secret_in(pasteboard: &objc2_app_kit::NSPasteboard, change_count: isize) -> bool {
    if pasteboard.changeCount() != change_count {
        return false;
    }
    pasteboard.clearContents();
    true
}

pub fn read_paste() -> Result<Option<String>> {
    let mut clipboard = arboard::Clipboard::new().context("Cannot open clipboard")?;
    // Match Orca: text wins when both text and image formats are available.
    if let Some(text) = clipboard_text(&mut clipboard) {
        return Ok(Some(text));
    }
    match clipboard.get_image() {
        Ok(image) => save_image(&image, &std::env::temp_dir()).map(Some),
        Err(arboard::Error::ContentNotAvailable) => Ok(None),
        Err(error) => Err(error).context("Cannot read clipboard image"),
    }
}

/// True where the OS exposes the X11/Wayland PRIMARY selection.
#[cfg(target_os = "linux")]
pub const PRIMARY_SELECTION: bool = true;
#[cfg(not(target_os = "linux"))]
pub const PRIMARY_SELECTION: bool = false;

/// Linux PRIMARY selection text, for middle-click paste. Read in a platform
/// job, never during rendering: a slow owner can block the request.
#[cfg(target_os = "linux")]
pub fn read_primary() -> Result<Option<String>> {
    use arboard::{Error, GetExtLinux, LinuxClipboardKind};
    let mut clipboard = arboard::Clipboard::new().context("Cannot open clipboard")?;
    let text = match clipboard
        .get()
        .clipboard(LinuxClipboardKind::Primary)
        .text()
    {
        Ok(text) => text,
        Err(Error::ContentNotAvailable) => return Ok(None),
        Err(error) => return Err(error).context("Cannot read primary selection"),
    };
    Ok(primary_text(text))
}

#[cfg(target_os = "linux")]
fn primary_text(text: String) -> Option<String> {
    let text = text.replace("\r\n", "\n");
    (!text.is_empty()).then_some(text)
}

#[cfg(not(target_os = "linux"))]
pub fn read_primary() -> Result<Option<String>> {
    Ok(None)
}

/// Longest wait for a vim clipboard read; a slow owner (X11/Wayland)
/// costs at most this, then the editor uses its own register.
const READ_TEXT_WAIT: std::time::Duration = std::time::Duration::from_millis(50);

type TextReply = std::sync::mpsc::Sender<Option<String>>;

/// Clipboard text only, for vim `p`/`P` and register snapshots in the
/// native editor. Read on those keypresses, never per frame. A worker
/// thread owns the clipboard, so the GUI waits at most [`READ_TEXT_WAIT`].
pub fn read_text() -> Option<String> {
    static WORKER: std::sync::OnceLock<Option<std::sync::mpsc::Sender<TextReply>>> =
        std::sync::OnceLock::new();
    let worker = WORKER.get_or_init(|| {
        let (requests, inbox) = std::sync::mpsc::channel::<TextReply>();
        std::thread::Builder::new()
            .name("vim-clipboard".into())
            .spawn(move || {
                let mut clipboard = None;
                for reply in inbox {
                    if clipboard.is_none() {
                        clipboard = arboard::Clipboard::new().ok();
                    }
                    let text = clipboard.as_mut().and_then(clipboard_text);
                    // The GUI may have stopped waiting; that is fine.
                    let _ = reply.send(text);
                }
            })
            .ok()?;
        Some(requests)
    });
    let (reply, answer) = std::sync::mpsc::channel();
    worker.as_ref()?.send(reply).ok()?;
    answer.recv_timeout(READ_TEXT_WAIT).ok().flatten()
}

/// Non-empty clipboard text with CRLF line ends as LF.
fn clipboard_text(clipboard: &mut arboard::Clipboard) -> Option<String> {
    let text = clipboard.get_text().ok()?;
    (!text.is_empty()).then(|| text.replace("\r\n", "\n"))
}

fn save_image(image: &arboard::ImageData<'_>, directory: &Path) -> Result<String> {
    let bytes = image
        .width
        .checked_mul(image.height)
        .and_then(|n| n.checked_mul(4));
    ensure!(
        image.width > 0
            && image.height > 0
            && bytes == Some(image.bytes.len())
            && image.bytes.len() <= 128 * 1024 * 1024,
        "Clipboard image is invalid or exceeds 128 MiB"
    );
    let width = u32::try_from(image.width)?;
    let height = u32::try_from(image.height)?;
    // NamedTempFile creates a private, exclusive file (0600 on Unix).
    let mut file = tempfile::Builder::new()
        .prefix("terminator-paste-")
        .suffix(".png")
        .tempfile_in(directory)
        .context("Cannot create clipboard image file")?;
    image::write_buffer_with_format(
        &mut file,
        &image.bytes,
        width,
        height,
        image::ExtendedColorType::Rgba8,
        image::ImageFormat::Png,
    )
    .context("Cannot encode clipboard image")?;
    // Keep it after GUI exit: daemon-owned agents may read the path later.
    // The OS owns eventual temp-directory cleanup.
    let (_, path) = file.keep().context("Cannot retain clipboard image file")?;
    Ok(terminator_core::quote(&path.to_string_lossy()))
}

pub fn take_image_paste(
    events: &mut Vec<eframe::egui::Event>,
    modifiers: eframe::egui::Modifiers,
) -> usize {
    // On Linux ordinary Ctrl+V remains terminal input (^V).
    if !cfg!(target_os = "macos") && !(modifiers.command && modifiers.shift) {
        return 0;
    }
    let mut count: usize = 0;
    events.retain(|event| {
        if matches!(event, eframe::egui::Event::Paste(text) if text.is_empty()) {
            count = count.saturating_add(1);
            false
        } else {
            true
        }
    });
    count
}

fn copy_key(event: &eframe::egui::Event) -> bool {
    use eframe::egui::{Event, Key};
    matches!(event, Event::Key { key: Key::C, modifiers, .. }
        if copy_modifiers(*modifiers))
}

fn copy_modifiers(modifiers: eframe::egui::Modifiers) -> bool {
    !modifiers.alt
        && if cfg!(target_os = "macos") {
            modifiers.mac_cmd
        } else {
            modifiers.ctrl && modifiers.shift
        }
}

pub fn terminal_copy_requested(
    events: &[eframe::egui::Event],
    modifiers: eframe::egui::Modifiers,
) -> bool {
    use eframe::egui::Event;
    events.iter().any(|event| {
        matches!(event, Event::Copy if !modifiers.ctrl || copy_modifiers(modifiers))
            || matches!(event, Event::Key { pressed: true, .. } if copy_key(event))
    })
}

/// Consume every representation of a copy chord only when text is available.
/// Plain Ctrl+C remains an interrupt, including with selected text or a hovered path.
pub fn take_terminal_copy(
    events: &mut Vec<eframe::egui::Event>,
    modifiers: eframe::egui::Modifiers,
    selection: &str,
) -> Option<String> {
    use eframe::egui::Event;
    if selection.is_empty() || !terminal_copy_requested(events, modifiers) {
        return None;
    }
    let control = modifiers.ctrl
        || events.iter().any(|event| {
            matches!(event, Event::Key { modifiers, .. } if copy_key(event) && modifiers.ctrl)
        });
    events.retain(|event| {
        !matches!(event, Event::Copy)
            && !copy_key(event)
            && !matches!(event, Event::Text(text)
                if text == "\u{3}" || (control && matches!(text.as_str(), "c" | "C")))
    });
    Some(selection.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Event, Modifiers};
    use std::borrow::Cow;

    fn key_c(modifiers: Modifiers, pressed: bool) -> Event {
        Event::Key {
            key: eframe::egui::Key::C,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        }
    }

    #[test]
    fn selected_terminal_path_copies_with_platform_copy_or_native_copy() {
        let path = "src/a folder/日本.rs:17";
        for (mut events, modifiers) in [
            (vec![key_c(copy_chord(), true)], copy_chord()),
            (vec![Event::Copy], Modifiers::NONE),
        ] {
            assert_eq!(
                take_terminal_copy(&mut events, modifiers, path).as_deref(),
                Some(path)
            );
            assert_eq!(events.len(), 0);
        }
    }

    fn copy_chord() -> Modifiers {
        if cfg!(target_os = "macos") {
            Modifiers::MAC_CMD
        } else {
            Modifiers::CTRL | Modifiers::SHIFT
        }
    }

    #[test]
    fn copying_a_selection_consumes_the_copy_chord_once() {
        let paste = Event::Paste("other".into());
        let mut events = vec![key_c(copy_chord(), true), Event::Copy, paste.clone()];
        assert_eq!(
            take_terminal_copy(&mut events, copy_chord(), "path"),
            Some("path".into())
        );
        assert_eq!(events, [paste]);
        assert_eq!(take_terminal_copy(&mut events, copy_chord(), "path"), None);
    }

    #[test]
    fn selected_text_or_a_hovered_path_never_consumes_plain_control_c() {
        for selection in ["selected text", "src/hovered.rs"] {
            for original in [
                vec![key_c(Modifiers::CTRL, true)],
                vec![Event::Text("\u{3}".into())],
                vec![Event::Copy],
                vec![
                    key_c(Modifiers::CTRL, true),
                    Event::Copy,
                    Event::Text("\u{3}".into()),
                ],
            ] {
                let mut events = original.clone();
                assert_eq!(
                    take_terminal_copy(&mut events, Modifiers::CTRL, selection),
                    None
                );
                assert_eq!(events, original);
            }
        }
    }

    #[test]
    fn no_selection_leaves_control_c_and_native_copy_for_the_focused_widget() {
        let original = vec![
            key_c(Modifiers::CTRL, true),
            Event::Text("\u{3}".into()),
            Event::Copy,
        ];
        let mut events = original.clone();
        assert_eq!(take_terminal_copy(&mut events, Modifiers::CTRL, ""), None);
        assert_eq!(events, original);
    }

    #[test]
    fn selection_does_not_consume_ordinary_text_other_chords_or_key_release() {
        for (event, modifiers) in [
            (Event::Text("c".into()), Modifiers::NONE),
            (
                key_c(Modifiers::CTRL | Modifiers::ALT, true),
                Modifiers::CTRL | Modifiers::ALT,
            ),
            (key_c(Modifiers::CTRL, false), Modifiers::CTRL),
            (Event::Paste("path".into()), Modifiers::NONE),
        ] {
            let mut events = vec![event.clone()];
            assert_eq!(take_terminal_copy(&mut events, modifiers, "selected"), None);
            assert_eq!(events, [event]);
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn primary_selection_drops_empty_text_and_normalizes_crlf() {
        assert_eq!(primary_text(String::new()), None);
        assert_eq!(primary_text("a\r\nb".into()).as_deref(), Some("a\nb"));
    }

    #[test]
    fn image_paste_retains_unique_private_pngs_with_exact_pixels() {
        #[cfg(unix)]
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path().join("clipboard ' space");
        std::fs::create_dir(&dir).unwrap();
        let pixels = [255, 0, 10, 255, 0, 255, 20, 128];
        let image = arboard::ImageData {
            width: 2,
            height: 1,
            bytes: Cow::Borrowed(&pixels),
        };
        let first = save_image(&image, &dir).unwrap();
        let second = save_image(&image, &dir).unwrap();
        assert_ne!(first, second);
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            assert!(
                first == terminator_core::quote(&path.to_string_lossy())
                    || second == terminator_core::quote(&path.to_string_lossy())
            );
            #[cfg(unix)]
            assert_eq!(
                std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
            assert_eq!(image::open(path).unwrap().into_rgba8().as_raw(), &pixels);
        }
    }

    #[test]
    fn malformed_image_does_not_leave_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let image = arboard::ImageData {
            width: usize::MAX,
            height: 2,
            bytes: Cow::Borrowed(&[]),
        };
        assert!(save_image(&image, dir.path()).is_err());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn image_intent_is_consumed_once_and_text_is_untouched() {
        let mut events = vec![Event::Paste(String::new()), Event::Paste("hello".into())];
        let modifiers = Modifiers::COMMAND | Modifiers::SHIFT;
        assert_eq!(take_image_paste(&mut events, modifiers), 1);
        assert_eq!(take_image_paste(&mut events, modifiers), 0);
        assert_eq!(events, vec![Event::Paste("hello".into())]);
    }

    #[test]
    #[cfg(not(target_os = "macos"))]
    fn plain_control_v_is_left_for_the_terminal() {
        let mut events = vec![Event::Paste(String::new())];
        assert_eq!(take_image_paste(&mut events, Modifiers::CTRL), 0);
        assert_eq!(events.len(), 1);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn secret_pasteboard_marker_types_and_change_count_clear() {
        use objc2_app_kit::NSPasteboard;
        use objc2_foundation::NSString;

        let name = NSString::from_str(&format!("org.terminator.test.{}", terminator_core::id()));
        let pasteboard = NSPasteboard::pasteboardWithName(&name);
        let string_type = NSString::from_str(STRING_TYPE);
        let link = "terminator://pair?room=abc&s=secret";
        let lease = write_secret_to(&pasteboard, link).unwrap();
        let types: Vec<String> = pasteboard
            .types()
            .unwrap()
            .iter()
            .map(|kind| kind.to_string())
            .collect();
        assert!(types.contains(&CONCEALED_TYPE.to_owned()), "{types:?}");
        assert!(types.contains(&TRANSIENT_TYPE.to_owned()), "{types:?}");
        assert_eq!(
            pasteboard.stringForType(&string_type).unwrap().to_string(),
            link
        );
        assert!(clear_secret_in(&pasteboard, lease));
        assert!(
            pasteboard
                .stringForType(&string_type)
                .is_none_or(|text| text.to_string().is_empty())
        );

        let first = write_secret_to(&pasteboard, link).unwrap();
        let user = NSString::from_str("user text");
        pasteboard.clearContents();
        assert!(pasteboard.setString_forType(&user, &string_type));
        assert!(
            !clear_secret_in(&pasteboard, first),
            "a newer user clipboard is preserved"
        );
        assert_eq!(
            pasteboard.stringForType(&string_type).unwrap().to_string(),
            "user text"
        );
    }
}
