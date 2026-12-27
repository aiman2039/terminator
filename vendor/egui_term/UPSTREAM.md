Vendored from https://github.com/kemokempo/egui_term at 31bbc7ab8503c9518fcee5717cfa29011e59f451. MIT license retained. Workspace manifest simplified. egui is 0.38. `MouseWheel` matches include `source`. The terminal widget role is `Role::Unknown`. Local changes are documented here as made. The repaint-budget key uses `Id::unique`.

Local integration changes: expose a path token lookup for the context menu; allow keyboard input to the focused terminal when the pointer is elsewhere while preserving pointer hit testing.

External link handling reserves Cmd/Ctrl primary clicks even in mouse mode so the widget does not also open the link. `TerminalBackend::url_at` gives the embedding app the URL under the pointer, so it can open links that it does not resolve itself.

## Coalesced drag reports (2026-12-27)

A motion-mode application receives one left-move report per uninterrupted run
of moves in a frame: `PointerMoved` events merge to the last position, and raw
`MouseMoved` deltas between them are dropped. Reports keep their order around
clicks, keys and wheels. A repeat of the last reported grid cell is skipped; a
press sets that cell and a release clears it. A report locks the terminal only
to read the mode, once, so the lock is free while the bytes are written.

If a button goes up without a release event (the pane was disabled, or a middle
button went up outside it), the application gets the release at the last
reported cell. Middle clicks go to an application that enables mouse reporting,
unless the viewport is parked in history.

## Selection settle request (2026-12-27)

`TerminalView::selection_settled` sets a flag when a left-button selection
gesture ends (a drag release or a double/triple-click selection). The embedding
app publishes the selected text as the Linux PRIMARY selection, so selecting
text in the terminal can be pasted with a middle click in another app.

## Middle-click primary paste request (2026-12-26)

`TerminalView::middle_click_paste` sets a flag on a middle click inside an
enabled terminal that is not in mouse-reporting mode. The embedding app reads
the Linux PRIMARY selection in a platform worker and pastes the text, so no
clipboard read runs during rendering.

## Ctrl digit control characters (2026-11-06)

Plain Ctrl-6 sends `0x1e` (Ctrl-^, the vim alternate file), Ctrl-2 and
Ctrl-Space send NUL, and Ctrl-/ sends `0x1f`, as in xterm and Alacritty.
Before this, only the Ctrl+Shift forms sent these characters.

## Lighter search rows (2026-11-06)

`search_rows` builds each row with the free function `search_row`. A row
with one char per cell leaves `SearchRow::columns` empty and
`SearchRow::column` maps a char index to its own column; only rows with
wide or combining chars keep the table. `TerminalBackend::last_painted`
reports when a pane last painted the backend.

## Merged cell backgrounds (2026-11-06)

`paint_terminal` merges runs of same-colored cell backgrounds on a row into
one rect and paints them all first, above the terminal background and under
text, cursor and underlines. A full-screen TUI no longer pushes one rect per
cell.

## One queued Wakeup per backend (2026-11-06)

The event subscription thread forwards a `Wakeup` only when none is waiting
in the app channel; the app calls `TerminalBackend::wakeup_received` when it
takes one. Heavy output in a hidden terminal no longer fills the unbounded
channel. Other events are forwarded as before.

## Selection text on demand (2026-11-06)

Superseded on 2026-11-15 (see "Input and backend hardening"): `sync` no
longer builds the selection text at all. `selectable_content` reads the
selection fresh from the terminal, for copy.

## Type-ahead prediction (2026-11-02)

`backend/typeahead.rs` adds local echo prediction for slow sessions
(Terminator #83). The behavior follows the JediTerm
`TerminalTypeAheadManager` tests as a specification; no JediTerm code is
copied. `BackendCommand::Write` records single printable ASCII keys;
`sync()` confirms them against the grid, measures key-to-echo time, and
fills `RenderableContent::predictions`. `paint_terminal` draws them in a dim
foreground with the cursor after the last one. Any other input, a mismatch,
the alternate screen, or a scrolled-back view clears them.
`TerminalBackend::set_type_ahead` selects Off, Auto (shown above 100 ms) or
On; `echo_latency` reports the measured time.

## Accessibility focus node (2026-10-20)

Register the terminal keyboard target with WidgetInfo before requesting focus.
An egui interaction alone does not add an accessibility node. Without this
node, AccessKit can panic when processing terminal or window focus changes.
The node contains only the label Terminal, not terminal contents.

The daemon answers terminal queries, so the widget does not send duplicate replies. Event subscription exits cleanly when its receiver is gone.

## Islands typography (2026-09-08)

Default size is 13 logical points. Font measurement applies 1.2 line spacing and
ceil-quantizes both cell dimensions once; PTY grid sizing, paint, cursor, selection,
mouse coordinates and pixel-wheel scrolling use that same geometry. Bold cells
use the host's optional `Terminal Bold` font family, falling back to the normal
family for other embedders. Default foreground/background are Islands Dark
#D1D3D9/#191A1C; terminal applications can still supply ANSI/truecolor colors.

## Plan 3 target actions (2026-09-08)

Added `LinkTarget` and `TerminalBackend::target_at`: a bounded logical-line scan
across grid wrapping and scrollback, skipping wide-character spacer cells, with
quoted-path tokenization and local underline rectangles. The widget performs no
filesystem access. The application resolves targets on its worker and supplies
hover actions. `TerminalView::external_links(true)` delegates modified-click
opening to the application while retaining terminal mouse reporting and ordinary
selection. Standalone users retain the original link behavior by default.

The native fixture checks pointer hover -> editor split; widget unit tests cover
quoted spaces, punctuation, wrapping, scrolling and wide-cell hit testing.

The flat terminal context menu adds `select_all()` and reads copied selection text
from the cached grid, including offscreen history, wrapped lines, combining marks,
and wide-cell spacing. Copying does not acquire an additional live terminal lock
while rendering. A regression checks offscreen copying and newline preservation.

## Agent terminal wheel scrolling (2026-09-14)

Wheel input now sends mouse wheel press reports when the terminal application
enables mouse reporting, allowing full-screen agents to scroll their own history.
Ordinary terminals retain local scrollback and alternate-screen arrow scrolling;
Shift bypasses mouse reporting. Pixel deltas still accumulate into complete rows.
Regression tests cover both wheel directions, partial trackpad deltas, and Shift.

## Terminal keyboard focus (2026-09-14)

Focused terminals lock Tab, arrow keys, and Escape to terminal input using egui's
focus event filter. This prevents widget navigation from briefly focusing and
highlighting dock separators. A headless egui regression covers Tab, Shift+Tab,
arrows, Escape, and repeated presses while confirming input remains available.

## Viewport snapshot and style-run paint (2026-09-19)

`last_content.grid` is a viewport-sized copy (`display_offset` 0). Live 10k
history stays in `FairMutex<Term>`. `RenderableContent.display_offset` is the
live scroll for mouse reports and host fixtures. Copy uses
`Term::selection_to_string()` cached in `selected_text`. `open_link` reads the
live grid. Paint groups same-style cells into one `LayoutJob` galley with
`extra_letter_spacing` so glyphs sit on the integer cell grid (cursor, wrap, and
text stay aligned). `TerminalSize::from_layout` is the single pane-to-grid
mapping; the host PTY is created at the painted size instead of 80×50.

## Mouse-mode selection and copy (2026-09-17)

Live left drags go to programs requesting button or any motion (1002/1003).
Shift keeps host selection. Click-only mode and scrollback keep host selection.
Wheel still sends mouse reports (Shift bypasses to local scroll).
Pointer release outside the pane ends the drag. Empty Copy does not write an
empty clipboard (Linux Ctrl+C still interrupts when there is no selection).
`sync()` snapshots the visible grid only after PTY/output/scroll/resize;
selection updates the cached range and copy string in place. Widget sense is
`click_and_drag` so the pointer stays captured.

## Ctrl+E text is ENQ (2026-09-21)

A Ctrl+letter `Event::Text` (`"e"` while Control is held) is written as the C0
byte. It used to be ignored whenever a binding existed, which dropped Ctrl+E
when the Key event had been stamped without Control. The Key event is skipped
when that Text event is also in the frame, so the byte is written once.
Ctrl+A stays `0x01`. Command chords are unchanged.

## Unbound Command/Ctrl chords (2026-09-16)

Keys with no static binding are no longer dropped while Ctrl or Command is
held (egui-winit omits `Event::Text` for those modifiers). Unbound chords are
written as kitty CSI u: Command is Super (`Cmd+E` → `CSI 101;9 u`), Ctrl stays
Ctrl. Existing bindings still win (Ctrl+A–Z C0, arrows, macOS Cmd+C/V copy and
paste). Alt-only letters remain Text events so Option continues to compose.

Modified navigation keys and F1–F12 preserve the protocol's CSI letter/tilde
suffixes instead of emitting private-use CSI u codes. Regression coverage checks
all navigation keys, F1–F12, and the F13/F35 CSI u boundaries.

## 2026-09-15: hover wheel routing and local-history bypass

Wheel eligibility now follows the enabled, clipped response under the pointer,
independently of keyboard focus. Consumed raw wheel events and egui's derived
smooth delta are removed from enclosing scroll controls. Application wheel reports
use current viewport pointer coordinates. Per-view point and line fractions reset
on hover loss, gesture start/cancellation, or an idle gap; page units use the visible
row count. Shift sends `ScrollLocal`, bypassing both application mouse reporting
and alternate-scroll arrow translation. Ordinary `Scroll` retains mode-controlled
alternate scrolling. The host disables terminal responses during blocking overlays
and disabled editor-close states. See `docs/VALIDATION.md` for native versus live
Codex verification boundaries.

## In-terminal literal find (2026-09-20)

New `find` module with a UI-free literal matcher (`find_in_rows`, char-offset
hits, `MAX_MATCHES` cap) plus widget unit tests. `TerminalBackend::search_rows`
extracts per-row text and grid columns across the live grid including retained
scrollback (wide-char spacers skipped, trailing whitespace trimmed); `find`
maps hits to `FoundMatch` grid coordinates; `reveal_grid_line` scrolls the
viewport with a two-line margin via local `Scroll::Delta` only, so it never
writes to the PTY and stays a no-op in alt-screen mode. `TerminalView::
find_highlight` paints other matches dimmed and the current match in the
selection color, with ranges grouped by line once per frame. Wrapped logical
lines stay split across rows, so matches cannot span rows in v1.

## Alternate-scroll respects application cursor keys (2026-09-25)

Wheel scrolling on the alternate screen with alternate-scroll enabled always
emitted SS3 (`ESC O A/B`), even when the application had not set DECCKM
application-cursor mode and expected CSI (`ESC [ A/B`) — the same distinction
the keyboard arrow bindings already make. Those wheels were ignored by such
agents, so scrolling felt dead. The byte encoding moved into `scroll_key_bytes`,
which follows `APP_CURSOR` like the bindings do. Unit tests cover CSI without
application cursor, SS3 with it, both directions, and zero delta.

## Bracketed paste for pasted text (2026-09-28)

Pastes wrote the clipboard text to the PTY verbatim, so multi-line pastes
arrived as line-by-line submits: at a shell prompt each newline ran a command,
leaving nothing editable to backspace through. `paste_input` now normalizes
newlines to carriage returns (the shared terminal paste convention) and wraps
the text in `ESC [ 200 ~` / `ESC [ 201 ~` markers when the application enabled
bracketed paste (mode 2004), so shells and TUIs insert the paste as one
editable block and backspace can cross its newlines. Both paste paths use it:
the widget's `Event::Paste` handling and the application's clipboard-Paste
command. Unit tests cover bracketed and plain pastes, CRLF normalization, and
the empty paste.

## Coalesced PTY repaint wakeups (2026-09-29)

The PTY event subscription thread called `request_repaint()` for every
terminal event, so a fast-producing terminal woke the UI thread once per
event and could hold the window at back-to-back full frames. It now calls
`request_repaint_after(16 ms)`; egui keeps the smallest pending deadline, so
a burst coalesces into at most one frame per 16 ms while hidden panes are
still updated lazily on their next paint. Host-side behavior is unchanged:
the application already drops backends for terminals it is not painting.

## Painted-only 30 fps repaint wakeups (2026-09-29)

Terminal output still forced 60 fps full-window frames, including for a
terminal an agent was animating while it was not on screen. The subscription
thread now uses a leading-edge 33 ms throttle (about 30 fps): an event after an
idle period calls `request_repaint()` immediately, so the first echo after a
keystroke is not delayed, while a sustained burst keeps a pending
`request_repaint_after` cap. It only wakes the UI when the backend was painted
in the current frame: `TerminalBackend::set_painted` is cleared for every
backend at frame start (including before the host's exit-screen early return)
and set by the host when the terminal is drawn. A hidden terminal records
`grid_dirty` but does not wake the UI, so its next paint picks up the new grid
instead of driving frames the user cannot see.


## Shared output repaint budget and parsed colors (2026-09-30)

Visible terminal panes now share a context-local repaint budget. The budget is
reset by actual paints (`set_painted(true)`), not by independent subscription
threads' last immediate wakeups. This avoids staggered panes multiplying output
frames and a scheduled frame being immediately followed by another leading-edge
wake. Hidden panes still only mark their grids dirty. Output after an idle period
can wake immediately; input events remain independent of the output budget.

TerminalTheme parses palette strings once into an immutable, Arc-shared color
array. Named/indexed colors use direct lookup, including the xterm cube and
grayscale ramp; truecolor stays direct RGB. Default themes share one initialized
table, avoiding rebuilding a discarded default table on every widget creation.
The host caches its configured theme until foreground/background changes.
Regressions cover shared frame deadlines, idle wakeups, separate contexts,
indexed colors, custom colors, bright-foreground fallback, and theme sharing.

## Cached default keymap (2026-09-30)

`TerminalView::new` used to call `BindingsLayout::new()` on every frame. The
default keymap now lives in a `OnceLock` behind `Arc`. `new` clones that
`Arc`. `add_bindings` uses `Arc::make_mut`, so a custom layout copies once
and does not mutate the shared default. `sync` is unchanged: an idle PTY
still skips the viewport copy unless the grid is dirty.

## Scroll-frame font-measurement costs (2026-09-30)

Wheel handling measured the cell font twice per scroll frame and paint took
two separate font-atlas locks (bold-family probe plus glyph width). The wheel
path now measures once and paint reads both values under one lock. No
behavior change; existing scroll unit tests cover the path.

## Terminal focus no longer steals from other widgets (2026-09-30)

`focus_terminal` unconditionally called `request_focus` every frame a pane was
the active session. Because the terminal repaints after the sidebars, clicking a
sidebar text field focused it and the terminal pulled focus back in the same
frame, so the field never kept focus and keystrokes reached the shell. Focus is
now requested only when nothing is focused or the terminal itself already holds
focus; egui's press-based focus surrender hands focus to the terminal when the
user clicks it. Regression: `terminal_focus_does_not_steal_from_another_widget`.

## Wheel scrolls during a selection drag (2026-10-01)

For host selection, pinning the moving end to a stationary
pointer does not select the line that enters at the far edge of the viewport.
A drag wheel grows the selection by the lines the viewport actually moved.
Primary history, including mouse-reporting terminals that are not on the
alternate screen, uses `ScrollLocal` and extends by the display-offset change.
That change is zero at a history boundary or when the grid has no scrollback,
so the selection stays put. The alternate screen reports the wheel to the
agent and grows by the reported line count. A stationary pointer inside the
pane does not `SelectUpdate` in that same frame; the extended end stays until
the pointer moves. Holding the pointer outside the pane keeps scrolling and
pins the end to that edge. An application clear during the drag restores the
selection with the original press point still fixed, so an upward drag keeps
its bottom endpoint when the pointer moves again. A scroll in that moment
restores the cleared range before extending it. A same-row drag compares
columns, so a right-to-left selection keeps the press cell. Output scrolling
rotates the selection's fixed end and leaves the stored anchor coordinate
behind; a later wheel reads that fixed end from the selection instead of
matching the stale coordinate. Plain (non-drag)
wheel routing is unchanged. Regressions:
`alternate_screen_local_scroll_does_not_move_the_viewport`,
`drag_scroll_selects_the_history_line_that_enters_the_view`,
`local_scroll_extends_by_the_lines_the_viewport_moved`,
`local_scroll_extends_the_selection_to_the_cell_under_the_pointer`,
`local_scroll_with_no_history_does_not_grow_the_selection`,
`reviving_a_cleared_selection_keeps_the_dragged_text`,
`reviving_an_upward_drag_keeps_the_bottom_endpoint`,
`backward_same_row_drag_keeps_the_press_cell_when_scrolling`,
`extend_after_clear_keeps_the_previous_selection`,
`output_during_drag_does_not_swap_fixed_endpoint`,
`stationary_drag_inside_the_pane_does_not_reset_the_selection`,
`wheel_during_drag_on_the_alternate_screen_scrolls_the_agent_and_updates_the_selection`,
`wheel_during_drag_on_the_primary_screen_scrolls_history_and_updates_the_selection`,
`drag_outside_an_alternate_screen_scrolls_the_agent`.

## Test-only drag helper (2026-10-01)

`scroll_local_drag` is only called from widget unit tests, so it is gated
with `#[cfg(test)]` to avoid a `dead_code` warning in normal builds.

## Wheel reaches an agent that is not scrolling (2026-10-03)

A wheel inside a full-screen agent sometimes did nothing. Three causes:

- A missed mouse-up left the selection drag active, so later wheels took the
  local-scroll path. On the alternate screen that path cannot move.
- macOS reports momentum-begin as a new gesture start. Resetting the pixel
  accumulator there dropped a partial line, so a slow trackpad scroll never
  reached one cell.
- The alternate screen has no scrollback. With mode 1007 off and mouse
  reporting off, the wheel was a local scroll that did not move. Cursor keys
  are now sent for any alternate-screen wheel that is not a mouse report.
  Routing and SGR-versus-X10 encoding use the live terminal mode, not the
  painted snapshot. A wheel forwarded to the application also returns a
  viewport that was parked in history to the live screen. SGR rows are
  clamped to 1-based coordinates so a scrolled point is not a negative row.

Tests: `trackpad_start_does_not_drop_a_partial_line`,
`a_missed_mouse_up_does_not_keep_the_wheel`,
`alternate_screen_wheel_reaches_the_app_without_mode_1007`,
`revealing_a_scrolled_view_returns_to_the_live_screen`.

## Terminal focus and interrupt input (2026-10-21)

An explicit pointer press takes terminal keyboard focus before input is read,
including when another editor currently holds it. Passive painting still leaves
other widgets focused. A native Copy event with plain Control held writes ETX
even when terminal text is selected. Command+C and Ctrl+Shift+C keep copying.

## Failed link open does not panic (2026-11-06)

`open_link` panicked when the OS could not open a Cmd-clicked link. It now
writes the error to stderr and returns, so the GUI stays up.

## OSC 8 hyperlinks (2026-11-09)

Link hit testing reads the alacritty cell hyperlink (`Cell::hyperlink()`)
first. `target_at` returns the URI as the target text, the linked cells as
the underline rects, and `LinkTarget::hyperlink = true`. Link hover and
open (`LinkAction::Hover`/`Open`) also prefer the hyperlink URI over the URL
regex. Test: `osc8_hyperlink_target_is_its_uri_not_the_text`.

## Shell integration marks (2026-11-12)

alacritty ignores OSC 133 / OSC 633 `A`/`B`/`C`/`D`. `backend/marks.rs`
wraps the PTY (`MarkedPty`, an `EventedPty`/`EventedReadWrite` over
`tty::Pty`) and rewrites each mark into an OSC 8 hyperlink with the private
URI scheme `terminator-mark:` (prompt text `A`..`B`, command output
`C`..`D`; the next prompt URI carries the last exit code as `?last=N`).
The links live in the cells, so prompt positions follow scrollback, reflow
and history trimming. A mark split across reads is held back (at most 64
bytes); longer, unknown or malformed OSCs pass through unchanged. Reads are
sized so the rewritten bytes always fit the event loop buffer. Hover, link
hit testing and link open ignore mark links (`user_link`).
`backend/prompts.rs` adds `prompt_marks` (cached full-grid scan, at most
every 250 ms), `jump_to_prompt`, `select_command`, `last_command_output`
and `take_ended_commands` (command durations from `C` to `D`). All are
local: nothing writes to the PTY. New dependency: `polling` (already used by
alacritty_terminal) for the wrapper traits.

Tests: `prompt_and_output_marks_become_private_links`,
`marks_split_at_every_byte_rewrite_like_whole_reads`,
`other_sequences_pass_through_unchanged`,
`malformed_and_oversized_marks_pass_through_unchanged`,
`only_a_started_command_is_logged_when_it_ends`,
`prompts_are_found_with_the_exit_code_of_their_command`,
`prompts_keep_their_place_after_scrolling_into_history`,
`mark_links_are_not_link_targets`, and the real-PTY check
`marks_from_a_real_pty_drive_jumps_selection_and_output_copy`.

## Keyboard hints and copy mode (2026-11-12)

`backend/hints.rs` adds `TerminalBackend::visible_targets`: every token on
screen that pointer hover would find (same `target_at_content` rules, OSC 8
links included, mark links excluded). `backend/copy_mode.rs` drives
alacritty's vi mode from the embedding app: `set_copy_mode`,
`copy_mode_command` (`CopyCommand`: vi motions, scroll, top/bottom,
select simple/lines/block, clear), `copy_mode_cursor` and `has_selection`.
Nothing in either writes to the PTY. `TerminalSize::rows` exposes the
visible row count. `lib.rs` re-exports `CopyCommand`, alacritty's
`SelectionType` and `ViMotion`.

Test: `copy_mode_moves_a_cursor_and_selects_lines_without_input` (real PTY).

## Kitty keyboard protocol, disambiguate flag (2026-11-12)

The backend turns on alacritty's `Config::kitty_keyboard`, so the program's
`CSI > flags u` / `CSI < u` / `CSI = flags ; mode u` set
`TermMode::DISAMBIGUATE_ESC_CODES` and friends. Query replies stay with the
owning daemon (`kitty-keyboard-v1`), which also replays the pushed flags on
reattach. With flag 1 on, `keyboard::kitty_disambiguated` sends Esc as
`CSI 27 u` and modified Enter, Tab and Backspace as `CSI code ; mods u`
(Shift+Enter is `CSI 13;2u`). Plain Enter/Tab/Backspace, Shift+Tab
(`CSI Z`), Ctrl+letter (C0) and Alt text keep their legacy bytes; flags 2,
4, 8 and 16 are not implemented. Without the flag the encoding is
unchanged.

Tests: `kitty_disambiguate_makes_modified_enter_and_escape_distinct`,
`without_the_kitty_flag_encoding_is_unchanged`,
`kitty_flag_does_not_take_the_copy_chord`,
`a_pushed_kitty_flag_sets_the_mode_and_a_pop_clears_it`.

## Input tap for broadcast input (2026-11-12)

`TerminalView::input_tap(&mut Vec<Vec<u8>>)` receives a copy of each PTY
write that a key, text or paste event made; mouse reports, wheel
scrolling and clipboard copies are not copied. Terminator's broadcast
input sends those bytes to the other terminals of a tab. Without a tap
the view is unchanged.

Test: `input_tap_copies_key_writes_but_not_mouse_reports`.

## Input and backend hardening (2026-11-15)

- `paste_input` drops ESC and ETX from the text when bracketed paste is
  on (as alacritty does), so a pasted `ESC[201~` cannot end the bracket
  early. Test: `bracketed_paste_cannot_be_ended_early_by_pasted_end_marker`.
- `RenderableContent::selected_text` is removed. `sync` and selection
  commands no longer build the selection text; `has_selection()` reads the
  range, and `selectable_content` builds the text on demand (copy, menu
  action). This replaces the 2026-11-06 note above. Test:
  `frame_content_reports_a_selection_without_building_its_text`.
- `LinkAction::Open` looks up the OSC 8 link or URL match again at the
  click point in the current grid (checked access) instead of indexing the
  stored hover range, which a resize could leave past the row end. This
  also removes a second term lock in the old `open_link` while
  `process_command` held it. A resize clears the hover. Tests:
  `link_open_reads_the_link_under_the_click_after_a_resize`,
  `link_open_returns_the_whole_url_under_the_click`.
- URL hover reuses the backend's one compiled `RegexSearch` instead of a
  clone on each pointer move.
- The last Resize request is stored also when the pane is smaller than one
  cell, so that pane is not a resize (and a dirty grid) on every frame.
  Test: `pane_smaller_than_one_cell_is_not_a_resize_on_every_frame`.
- `CommandLog::marks_seen` records that the PTY stream carried a shell
  mark. `prompt_marks()` skips the full-grid scan until then. Test:
  `shell_without_marks_never_reports_a_mark_seen`.

## OSC 7 folder reports (2026-11-18)

The mark reader also takes OSC 7 (`ESC ] 7 ; file://host/path`) out of the
stream (alacritty ignores it) and keeps the newest payload, not decoded, in
`CommandLog`. `TerminalBackend::reported_cwd` returns it; the app uses it as
a display hint only (the Explorer root of an SSH terminal). A payload is held
back up to 4096 bytes (`RESERVE` grows to match); a longer one, and other OSC
numbers that start with `7`, pass through unchanged. A report wakes the app
like an ended command. Tests:
`osc7_folder_reports_are_kept_and_removed_from_the_stream`,
`other_osc_numbers_starting_with_7_and_oversized_reports_pass_through`.
