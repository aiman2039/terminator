Vendored egui-winit from https://github.com/emilk/egui at
4c1f2fae95475a40e524884ebb298bcb1714b08e (crates/egui-winit), originally 0.36.1.
The package version is 0.38.0 so it matches eframe 0.38. MIT and Apache-2.0
licenses retained. Cargo.toml is the published crate manifest.

## egui 0.38 (2026-12-09)

Applied the upstream egui-winit 0.37.0 → 0.38.0 source diff: IME cursor area
(`ime_cursor_rect_px`, now from `IMEOutput::cursor_rect`) is resent only when
it changed or the IME may have lost it (focus gained, `Ime::Enabled`,
`set_ime_allowed`); `WindowEvent::Moved` no longer repaints;
`monitor_refresh_rate` is filled; `embedded_views` is ignored in
`handle_platform_output`; `ColorImage::pixels()` replaces the private field.
The local patches below are unchanged.

## Viewport window handles (2026-11-17)

New `viewport_window.rs`: `State::take_egui_input` records the raw window
handle of its viewport in a main-thread registry, and dropping the `State`
removes it. `viewport_window(ViewportId)` returns a `ViewportWindow` that
implements `HasWindowHandle`. Terminator uses it to mount a Browser tab's
native webview in a floating pane window; eframe does not expose the windows
of child viewports. The one `unsafe` block (`WindowHandle::borrow_raw`) is
there; the app crate stays `forbid(unsafe_code)`. No behavior change for
input or rendering.

## Alt chords are not clipboard commands (2026-11-12)

`is_cut_command`, `is_copy_command` and `is_paste_command` no longer match
when Alt is held. Cmd+Alt+V (New VNC viewer) and Cmd+Alt+C (Copy working
directory) are app shortcuts; before this they became `Event::Paste` /
`Event::Copy` and the Paste went to the focused terminal. Plain Cmd+C/X/V
(and Ctrl+Shift+C/V on Linux) are unchanged.

## eframe 0.37 surface (2026-10-24)

eframe 0.37 calls APIs that the 0.36 fork did not have. This fork now has
`MouseWheel` `source`, `ActionRequested::Screenshot` as `ScreenshotCallback`,
`PaintWhileHidden`, `apply_monitor_to_window_attributes`,
`State::clipboard_image`, `State::set_clipboard_shortcuts`, primary-selection
clipboard text, and the egui 0.37 `WindowSettings` restore shape.
`accesskit_winit` is 0.34 so it shares egui's AccessKit `TreeUpdate`.
Image-only keyboard paste still emits an empty `Event::Paste`.

## Missing accessibility focus target (2026-10-20)

Check egui's complete accessibility update before passing it to AccessKit.
If the focused node is absent, use the window root and log a warning. The
regression requests focus with `Id::unique`. This
prevents a malformed focus request from causing an AccessKit panic during
the update or a later macOS window focus event. Incremental updates are
unchanged. This does not catch panics or resume an invalid consumer tree.

## Quiet fixture activation (2026-10-10)

With `test-support`, capture fixtures marked `TERMINATOR_TEST_BACKGROUND`
ignore viewport Focus and RequestUserAttention commands. Application code
still runs its logical focus transitions; native focus tests use an explicit
visible desktop. Normal builds and visible fixtures retain upstream behavior.
This prevents later focus requests from undoing the fixture's inactive window
configuration and triggering a macOS Spaces switch.

## Shift+Tab / Shift+Enter keep their identity (2026-09-27)

`apply_control_character` mapped any C0 `text_with_all_modifiers` byte back to
a letter, including the `\t` / `\r` AppKit reports for Tab and Enter without
any modifiers held. Shift+Tab arrived at the terminal as Ctrl+Shift+I (kitty
`CSI 105;6 u`) instead of Backtab (`ESC [ Z`), so terminal applications such
as Codex never saw the key. Bare Tab/Enter only worked because Ctrl+I and
Ctrl+M encode to the same bytes. Tab and Enter now bypass the remap; Ctrl+E
and the other control-letter recoveries are unchanged.

## Ctrl+E control character (2026-09-21)

AppKit delivers Ctrl+E as ENQ (`\u{5}`) in `text_with_all_modifiers`. If egui's
modifier snapshot does not yet have Control, the key event is a plain `E` and
the printable `"e"` is what remains. Map that C0 byte back to the letter and
set Control on the key event so the terminal binding sends `0x05`. Command
chords are unchanged (`text_with_all_modifiers` is not a C0 byte).

## Image-only paste intent (2026-09-14)

The keyboard paste branch now emits `egui::Event::Paste("")` when the OS
clipboard has no text, instead of dropping the shortcut. Terminator consumes
this event only in the focused terminal and asks its worker to read/save the
clipboard image. Nonempty text paste is unchanged; egui TextEdit explicitly
ignores empty paste events. The terminal context menu uses its own worker
request, avoiding eframe's text-only RequestPaste implementation.

No clipboard polling, image decoding, or filesystem work is added here.

## Native fixture rendering while occluded (2026-09-15)

An explicit `test-support` feature permits `TERMINATOR_TEST_RENDER_OCCLUDED` to
clear viewport occlusion only when `TERMINATOR_CAPTURE_PATH` is also set. This
lets eframe run actual UI/input passes for a background, click-through fixture
without raising it over the user's work. Minimized behavior is retained. Normal
packaging does not enable this feature, and normal application behavior is
unchanged without both fixture environment flags. Long-running live Codex tests
exposed the need: eframe otherwise keeps only logic/IPC running once covered.
