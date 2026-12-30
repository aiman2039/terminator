# Implementation architecture

All application code lives in this Cargo workspace. The root `../plan.md` records the interview specification.

- `terminator-core`: versioned length-prefixed JSON IPC, stable session/invocation identities, settings, lifecycle and notification transitions, local paths, and bounded helper execution.
- `terminator-daemon`: per-user Unix socket service, process-group/PTY ownership through `portable-pty`, SQLite state, bounded history, embedded editor ownership, and background notifications.
- `terminator-hook`: observational hook delivery, manual integration, installer commands, and a raw-terminal attachment bridge. It never prints permission decisions or starts an agent.
- `terminator-integrations`: managed JSON/TOML/plugin installation, normalized lifecycle events, and resume templates. Upstream hooks differ; unsupported events are not inferred from silence.
- `terminator`: `eframe`/`egui` native application with `egui_dock` layouts, `egui_term` terminals, asynchronous native `rfd` dialogs, filesystem/Git workers, and configurable editor/attention behavior.

## Fatal panics

Each binary installs a panic hook after data-directory init. A panic on the thread that called `install` writes `$data/crashes/{binary}-{timestamp}.log` (mode 0600, last 20 kept) with the message, location, thread, version, and a forced backtrace, then the process exits. The GUI also shows a native dialog with that path. The hook does not resume the process or recover poisoned locks. Panics on worker threads that are already `catch_unwind`'d stay `Failure::Panicked` and do not write dumps. Native aborts and segfaults are not caught. Closing the GUI still leaves daemon-owned PTYs running.

## Terminal boundary

The daemon, not the GUI or its bridge processes, owns the real shells and editor PTYs. The GUI uses the existing Alacritty-backed `egui_term` widget. Its child is a small attachment bridge connected to the daemon; losing that bridge does not terminate the original shell. Plain left-drag selects host text. A drag in an application that enables mouse drag or motion reporting (nvim, full-screen agents) goes to the application; Shift-drag, or a drag while the viewport is scrolled into history, selects host text there instead. A wheel outside a selection goes to an application that enables mouse reporting; Shift-wheel scrolls local history. On the alternate screen, a wheel that is not a mouse report is cursor keys even when mode 1007 is off, because that grid has no scrollback. A forwarded wheel also returns a viewport parked in history to the live screen. During a selection drag, the wheel extends the selection by the lines the viewport actually moved, including the row that enters the view. Primary history scrolls locally, even when mouse reporting is on and the alternate screen is not; a scroll that cannot move leaves the selection where it is. The alternate screen has no scrollback, so that drag wheel is delivered to the agent and the selection grows by the reported line count until the pointer moves. Empty Copy does not overwrite the clipboard. On Linux a middle click pastes the X11/Wayland PRIMARY selection; the GUI reads it on a platform worker, never during paint, and sends it through the same bracketed paste and broadcast path as the paste menu (mouse-reporting apps keep the click).

The daemon uses one `vt100` parser and screen model for bounded screen/history snapshots and terminal query responses through its callback API (xterm DA, DECRQM for alt-screen/mouse, OSC 4/10/11/12). The GUI retains the Alacritty-backed terminal widget. There is no duplicate daemon-side Alacritty parser. Reconnection sends generated screen/history state, followed by ordered raw output. Historical display goes through the parser and cannot replay clipboard/OSC side effects. Full compatibility with every vendor-specific terminal extension is not established by the current smoke suite.

Only visible terminal widgets remain attached in the GUI. Switching projects or hiding a tab releases the temporary bridge while preserving the daemon-owned session. Returning reattaches the same session. Slow subscribers are disconnected rather than blocking unrelated sessions; their next attachment obtains a fresh snapshot.

## Shell integration and terminal links

The wrapper startup files for zsh, bash and fish emit OSC 133 prompt and command marks, OSC 633 `E` (command line, zsh and fish) and `P;Cwd`. Set `TERMINATOR_SHELL_INTEGRATION=0` to turn them off. The daemon also accepts OSC 633 and the JetBrains OSC 1341 events from other shells. A second, light `vte` pass in the PTY reader (`crates/daemon/src/commands.rs`) finds the marks and the printed text between them; the `vt100` model stays the only screen state. Each live session keeps at most 500 command blocks (command, cwd, exit code, start/finish time, the last 64 KiB of output) in memory. Blocks are not written to disk and end with the session. The GUI asks for them with `CommandBlocks` only when the session's generation advertises `command-blocks-v1`. The terminal context menu opens a Commands page in the main pane: failed commands are red, one command's output can be copied, and a click scrolls the terminal to the command line. Blocks come only from marks, never from terminal text.

Terminal links: the widget extracts the token under the pointer; the GUI file worker resolves it, never the render loop. Link filters (`daemon_link/services/links.rs`) propose `path:line[:col]`, `path(line[,col])` and `file://` candidates; the first existing file wins. The daemon does not detect links: the GUI worker already runs off the render loop and has the session cwd, so no daemon request or capability is needed.

## Identity and persistence

A terminal ID is independent of its project path, PID, or provider conversation. Invocation IDs include the agent process identity and provider session; subagent events use a child invocation and never drive the parent's lifecycle. Hook events are deduplicated, exact duplicate requests change nothing, and sequence numbers are honored when provided. Open permission requests resolve per request key, not per run. Notification read/dismissal state is distinct from the observed agent state; bounded per-session alert traces explain each channel's send or suppression without prompt text.

Environment-based session capabilities are the fast path. For agents such as Muse that clear hook environments, installers include the local endpoint paths. The helper must then find an actual live ancestor shell in this daemon's inventory. It never correlates by working directory or window title. A provider running in an unrelated shared process cannot be assigned to a terminal by this fallback.

Live agent identity is observed separately from hook lifecycle. A daemon
background thread inspects owned live shells every two seconds against one
batched process inventory (`agent-presence-v1`). Exact executable names,
known Node/Bun entrypoints, and a shell script whose basename is a catalog
executable match the shared catalog (Codex, Claude Code, Pi, OpenCode, Grok,
Muse). Muse's installer is a bash script until it execs `muse-bin-<version>`.
Arguments, titles, output, and working directories never match. Roots keep their PID/start-time identity while running child
tools, nested agents under a recognized root are ignored, and sibling agents
each report. Observations ride snapshots additively, merge only from live
capable owners, are never persisted, and never emit lifecycle events,
notifications, or resume commands. Hook events carry helper-supplied ancestor
process identity that the daemon verifies against a fresh same-kind
observation before linking; unlinked events remain as Last reported state.
The inspector reuses its process inventory and only changes the revision when
presence identity, foreground association, or inspection outcome changes; it still
refreshes observation timestamps for hook validation. Independently of the
inspector thread, snapshot requests mark verified observations older than five
seconds unavailable and bump the revision once, before checking conditional
snapshot hints. A resumed successful inspection restores verification and bumps
the revision again. GUI presence freshness uses the last successful snapshot
reply (including unchanged replies), with owner
availability checked separately. Unchanged replies do not request a repaint.
Session presentations are cached until an accepted snapshot, local notice action,
snooze expiry, or freshness transition; diagnostic strings are built on hover.
Attention badges and navigation both exclude ended sessions. Navigation advances
from the active terminal, and unread rows retain creation-time ordering when read.

`catalog.sqlite3` holds shared projects, layouts, settings, worktrees and the active
owner. Registered generations each keep a separate `state.sqlite3`, history,
socket, authentication token, daemon lock and immutable executable copies. Only
the active owner saves shared workspace data; session stores reject foreign
ownership. Session UUIDs and their original generation remain unchanged across
upgrades. Catalog and owner revisions are tracked independently. IPC/database
versions reject incompatible future formats.

The core client routes workspace/creation requests to the active owner and
session requests to the original owner, aggregating their inventories. Attachment
bridges and shell hooks use the owner's endpoint and private helper. Environment-free
hooks require exactly one matching live ancestor across the inventory. GUI editor
close and Markdown preview sockets also resolve through the session owner.

Activation, creation admission, cwd updates and worktree mutations share a file
lock. A draining owner redirects requests before execution; clients retry only
that explicit rejection, never a timeout or uncertain creation response. Worktree
removal checks every owner and refuses when an unavailable owner prevents proof
of safety. Maintenance runs outside the socket accept loop. The active service
coordinates the global history budget by asking live owners to prune their own
files; retired history remains readable and is pruned by the active service.
Shared settings refresh without restarting any owned process.

Layout serialization normalizes non-finite initial rectangle coordinates used by the docking library. Tabs, proportions, and focused nodes survive restoration even when saved before the first layout pass.

Removing a project from the sidebar is a persisted navigation preference in
`ui-preferences.json`. Project/session records and layouts remain intact, including
unsaved daemon-owned editors. Empty/sidebar restoration filters hidden IDs rather
than accepting an older daemon's selected-project value. Explicit restoration,
folder reopening or session navigation reveals the existing project. Folder
opening resolves saved path aliases on its worker to avoid duplicate identities.

## Editing

Native Git comparisons use a shared two-face/syntect grammar set and the
native editor's syntax palette. Replacements use blue bands, additions green,
and deletions red. Split panes connect the actual old/new line spans through
the center gutter; hunk actions live in that gutter. Separate headers identify
the compared versions and repository-relative path. Hidden unchanged ranges
are clickable gaps; expanding one range runs on the CPU worker and preserves
the exact snapshot and hunk ranges used for mutations.

The native editor detects the bundled grammars by extension or common filename,
with dedicated JSONC/JSON Lines aliases. This is syntax highlighting, not
language-server support. Structure remains a document-symbol list for Rust,
Python, JavaScript and TypeScript in the main native editor, provided the
matching language server is available. It has no general local config or
Markdown outline; its empty states identify unsupported files and server issues.

Ordinary file opens reveal an existing view in the originating project before
creating another one. GUI open completions search all top-level groups and
split leaves, retain browser identity and dirty native buffers, and focus the
owning floating window when needed. Explicit native split and `:tabnew`
commands can still create additional views. Native Git comparisons include the
repository and staged/working side in their identity. Neovim review opens are
serialized per comparison and use the private review metadata to find an
existing matching session. They never infer the comparison side from an
editable tab title. Deferred focus retains the originating project so a later
completion does not switch back from a project the user selected meanwhile.

Native Git diffs retain exact snapshot text and explicit changed-line ranges.
The native viewer provides per-hunk Stage/Unstage, confirmed Discard, and a
bounded in-memory Undo history. Neovim CodeDiff snapshots remain read-only.
Mutations are ordered background jobs, serialized across diff tabs. Before
applying a patch, the job rechecks the displayed file, HEAD and index, checks
the patch with Git, then rechecks the complete target. Undo requires the exact
result of the previous action; it refuses intervening edits. Index actions use
`git apply --cached`; disk actions use `git apply`. Neither creates a commit.
Both diff sides and sidebar status refresh after an action. Undo history is
limited to sixteen actions per open diff tab and is not persisted.

Previous/Next and F7/Shift+F7 select changes in split or unified mode. Change
markers jump to the corresponding row. Context can expand in twenty-line steps
or show the complete file, and can collapse again. F4 or the Open control opens
the text editor at the selected change. Text supports drag selection and copy;
double-click selects a word. The Pencil control shows the complete snapshots
with independent text selections. Only the working-tree side can be edited.
Save uses the ordered diff mutation worker, checks the displayed snapshot
against disk, HEAD and index, and supports Undo. Failed saves retain the draft.
Closing a diff, its workspace tab, or the app requires saving or discarding
unsaved diff edits first. Staged snapshots remain read-only on both sides.

Terminal-editor mode passes only the absolute file operand to custom programs.
Known Vim, vi, Nano/Pico, and Emacs launchers receive their supported position
arguments. Neovim RPC, startup commands and autoread configuration belong to
embedded mode; ordinary embedded editors still load user configuration.

Embedded mode starts a real Neovim process with a private RPC endpoint and the user's normal configuration. It is rendered as a native terminal surface, not a web editor. The application supplies save-all and read-only disk-comparison commands; Neovim owns buffers, plugins, language tooling, autoread, and conflict prompts. Unsaved buffers survive GUI closure while the editor process remains alive. Reboot recovery relies on editor-native recovery, not terminal scrollback.

Native editor buffers are shared by path, while view actions carry the source
project, workspace group, leaf and tab index. Dragging a native editor transfers
the gesture to the workspace drop handler, including cross-tab and new-tab
drops. The dock releases its drag state at that handoff. Same-file view maps
are built from leaves, and each floating view has its own viewport identity.
Closing one view leaves its buffer and undo history available to the others.
These addresses are runtime state; the saved layout format is unchanged.

Native mode owns its buffers and LSP processes in the GUI. Rust and Python
servers run through the GUI service supervisor, keyed by language and project
root; they die with the GUI. Symbol rename is preview-first: the server only
proposes text edits. A filesystem worker checks project containment, regular
files, UTF-16 ranges, overlap, size, and disk snapshots before showing a diff.
The user must choose Apply. The worker stages replacements and rollback copies
beside each file, then rechecks content before replacing files. Affected native
buffers are read-only while Apply runs. Open clean native buffers reload after
success; dirty or version-changed buffers block the operation, and a buffer
that somehow becomes dirty during Apply is kept for review. Neovim-owned
buffers remain outside this flow.

Markdown is a presentation mode of an existing editor session, not another dock
tab identity or PTY. `markdown.rs` renders through `egui_commonmark`, and
`ui-preferences.json` stores modes by session ID. A tracked async actor polls visible previews at 350 ms intervals, with bounded
concurrency across editors. It uses bounded MessagePack requests on the
editor's existing Neovim socket, checking fast `nvim_get_mode` before requesting
text with `nvim_exec_lua`. No client process, new daemon request or runtime plugin
is needed, so older running daemons remain compatible. The expression resolves the
tab's file among loaded buffers and returns text only when its buffer number,
changed tick or modified state changes. Polling neither changes the active buffer
nor writes it. Terminal editors without a socket use a labeled saved-file view.
Native Markdown tabs use the same preview renderer from their GUI-owned text
buffer. They offer Edit, Preview, and Split views without a socket or PTY.
In Split, the pane under the pointer leads proportional scroll position and
the other pane follows. The heading menu opens a chosen heading in Edit.
Native Markdown source wraps inside its pane. The preview uses larger local
reading fonts without changing toolbar and sidebar text sizes.
The native source context menu uses the shared appearance menu style, icon
rows, and path header; editor actions remain owned by the native edit engine.
Mermaid fences render through Merman on the Markdown CPU worker, with bounded
SVG rasterization through the existing image decoder. Invalid diagrams remain
source code. No browser or remote resource is loaded for a diagram.
Blocking prompts or a 400 ms RPC deadline pause live updates while preserving
the last live snapshot; without one, the saved file is displayed. Refresh retains
cached unsaved text during a prompt, and normal polling resumes after the user
answers it. Markdown defaults to Preview; explicit Edit/Split choices persist.
The filename, flat mode tabs, refresh icon and pane close share one header row.
Only the filename owns caption rename/context actions; the separate controls do
not trigger filename clicks or close the editor accidentally.

Watch generations reject delayed results after navigation. Failed refreshes keep
the last preview with an error label. Local Markdown images use the bounded image
decoder through the shared filesystem/CPU pools, with a 32-image/64 MiB cache and stale-result
rejection. Hidden tabs release preview caches and image textures. Markdown links
are routed to explicit local-file or HTTP(S) opening actions; remote image fetches
and HTML execution are absent. Preview focus suppresses editor input, while the
original editor and its unsaved-close lifecycle remain daemon-owned.

## Local History

The daemon records file snapshots (`local-history-v1`) in
`$data/local-history` (mode 0700/0600): content-addressed blobs, one JSONL
index per file and a `labels.jsonl` of project-wide markers. Only the active
generation records. Its worker thread watches each local project root
recursively with `notify`, waits 500 ms of quiet per file, and skips `.git`,
gitignored paths (`git check-ignore`), swap files, binary or non-UTF-8 text,
files over 1 MiB, and content equal to the newest snapshot. SSH projects are
not watched. When a file without history changes, its Git index version is
saved first as a "Git index" baseline, so the timeline starts before the
change; files outside Git start at their first observed change. A hook event
that moves an agent into Running adds a "Before agent run" label (hook
lifecycle only, never terminal text). `LocalHistoryLabel` adds labels
explicitly; "before git checkout" labels are not recorded yet. Settings →
History → Local History days (default 7, 0 stops recording) sets retention;
the worker prunes expired entries and unused blobs once a day.
With `local-history-limits-v1` it also keeps at most
`local_history_file_entries` (default 200) snapshots per file and drops the
oldest entries of all files until the distinct blobs fit
`local_history_mib` (Settings → History → Local History MiB, default 512).
These limits run once a day and one minute after new snapshots. Days set
to 0 still keeps the store as it is: recording stops, nothing is deleted.
`LocalHistoryPage` returns the timeline in pages of at most 1000 entries, so
a long timeline never exceeds the IPC frame; the GUI uses it only when the
daemon advertises `local-history-limits-v1` and sends `LocalHistoryList` to
older daemons.

The GUI opens Local History from the Explorer file menu or the native editor's
pane tab menu, only when the daemon advertises the capability. The page fills the
main pane like Settings (not a layout tab): a timeline, and the native diff of
the selected snapshot against the file on disk. Revert asks for confirmation;
the daemon then saves the current content as "Before revert" and writes the
snapshot back. Snapshot ids are hashes that must belong to the requested
file's timeline, so requests cannot read or write outside the store.

## Platform boundaries

macOS builds use Cocoa/native dialogs and a locally signed `.app` bundle. Linux builds use native windowing with X11/Wayland and portal file dialogs. The daemon's OS-notification callback worker is separate from terminal handling. macOS pumps its native notification run loop on the daemon thread; Linux uses the desktop notification service. Desktop banners may include a platform sound name when `notification_sound` is on (`notification-sound-v1`). In-app attention stays silent. No Electron, Chromium, CEF, or Servo is included. GUI-only OS webview tabs use WKWebView / WebKitGTK via wry and die with the GUI.

## Phone page listener

`crates/daemon/src/remote_reply` owns the opt-in phone page (`remote-reply-v1`). A worker thread follows `Settings::remote_reply` once a second and runs an axum server on its own current-thread Tokio runtime, bound to `127.0.0.1` only. It holds a `Weak<Shared>` and calls the daemon in process: notice state from `State`, Peek from the session's vt100 screen, Reply through `Shared::forward_input` (no Enter), and Dismiss/Snooze through `Shared::handle(Request::Notice)`. Blocking work runs in `spawn_blocking`. Pairing codes and device hashes live in `Service` on `Shared`; the device file is in the shared data directory, so pairings outlive a daemon generation. The GUI talks to it only through `Request::RemoteReply` (pair, devices, revoke). The page (`crates/daemon/assets/remote_reply`) is plain HTML, CSS and JS, embedded with `include_str!`. See `docs/INTEGRATIONS.md` for the security rules.

## Appearance

`crates/app/src/appearance` owns the native look: theme colors and chrome
tints (`theme.rs`), editor tokens (`editor.rs`), the shared controls, bars and
rows, and one type and radius scale (`scale.rs`). Font roles are steps from a
13 pt base, like JetBrains `JBFont`: mini 9, caption 11, small 12, body 13,
large 14, heading 16 (semibold) and title 18. `apply` registers them as the
egui text styles, so `ui.heading()` and `TextStyle::Small` use the same sizes;
menus use one step less. Corner radii have four steps: extra small 2 (change
markers, underlines, meter and slider parts, pane drop outlines), small 4
(rows, chips, badges, checkboxes), medium 6 (controls, `WIDGET_RADIUS`) and
large 10 (windows, cards, menus and popups, `PANEL_RADIUS` and `MENU_RADIUS`).
Flush panels use `CornerRadius::ZERO`. The UI text size is not a user setting;
terminal and editor sizes are, and they stay outside the scale, as do the
Markdown preview reading sizes, the player spectrum and the VNC page
(`vnc_ui/`). The `appearance::scale_tests` guard fails on a literal font size
or corner radius in any other `crates/app/src` file.

## VNC ownership

The daemon owns VNC connections, the decoded framebuffer, saved-host
credentials (OS keychain) and saved-host thumbnails; the GUI owns view state,
scaling, fullscreen, shortcut capture and pickers. Closing a VNC tab detaches
the session; only an explicit Disconnect, the detached timeout or quitting
with "Disconnect all" ends it. With `vnc-shm-v1` the GUI reads frames from a
per-session memory-mapped file in the private runtime directory and accepts
only paths inside it; older daemons keep compressed frames over IPC. Records
of retired or unreachable generations are not merged into snapshots, since a
VNC connection cannot outlive its daemon. Keychain reads run on the session
thread, never inside a request. See `docs/VNC.md`.

## Chat ownership

The daemon owns native chats (`chat-v1`) and runs one `connor acp` process per
chat. The GUI draws the state and sends only on Enter or a click. Connor saves
the conversation; the layout keeps its thread ID. See `docs/CHAT.md`.

## Preview, metadata, and automation boundaries

Snapshot clients opt into `snapshot-chunks-v1` using `snapshot_chunks: true` on
the existing request envelope. The daemon advertises the capability; no new
request variant is sent to older daemons. Ordinary snapshots retain the single
`State` frame. Oversized snapshots use base64 `SnapshotChunk` frames with a
`last` marker, each below the unchanged 8 MiB frame limit. Clients deserialize
the payload incrementally. Saved notification details and pending attention are
preserved. Legacy clients receive an explicit update-required error when state
cannot fit their single-frame protocol; newer clients still accept old daemons.

Every attachment exit shuts down both socket directions, including write
timeouts and framing errors, so cloned input readers cannot keep failed output
connections alive. Reattachment still targets the original daemon-owned PTY.

Worktree removal checks every live session's ownership, recorded cwd and editor
file, plus current cwd of its process and descendants. Canonical paths cover
symlink aliases. Missing process identity/directory information refuses removal.
Creation, cwd reports and removal share a coordinator lock. Process inspection
is a point-in-time check; it cannot lock out arbitrary external OS or Git actions.

Image previews belong to the GUI and allocate no PTYs. Bounded filesystem and CPU workers
load raster/SVG data, with stale-generation rejection and a texture-memory budget.
Only paths are persisted in version-3 image-bearing layouts. HTML and http(s) pages use GUI-only `Tab::Browser` (layout version 6) with an OS
webview child view. v4 `Html` tabs migrate to `Browser` file targets. Covered
panes hide the native view. Legacy Player tabs (layout version 5) migrate to the single global Player view in the main pane.
Playback is GUI-only and uses the bounded async/native pipeline described below.
Hiding that view does not stop playback; GUI exit does. Radio UI is native egui. Unknown layout versions remain read-only. Explicit text/external
actions retain the editor paths. Open in browser still uses the system-browser worker.
Browser design mode (`browser/pick.rs`) is GUI-initiated and one-shot: the GUI
evaluates a picker script with JSON-quoted arguments, then polls a per-pick
window property with `evaluate_script_with_callback` (WKWebView and WebKitGTK do
not await a Promise there) until a click, Esc or navigation ends it. There is no
IPC handler, initialization script or custom scheme; the result is treated as
untrusted page text and is never saved in the layout.

`gui.sock` is a separate, mode-0600 authenticated GUI endpoint for explicit
presentation commands. It does not move PTY ownership into the GUI. The daemon's
existing protocol is unchanged; added requests are advertised through capabilities.
UI-control retries focus an already-visible session instead of duplicating it.
GUI Ping/Snapshot requests observe the GUI even while its daemon is unavailable;
presentation actions refresh daemon state before resolving their targets.

Git owns worktree state. The SQLite-backed application state records the project,
common Git directory, checkout path, creation time and removal marker. Creation
and removal are serialized against session creation; active sessions and Git's
own dirty/locked protections prevent destructive removal. Removed checkouts retain
history and their branch references.

Metadata work runs on its own coordinator, scoped to the selected directory and
session PID/start time. sysinfo identifies descendants; lsof reports their TCP
listeners. Optional gh lookups are read-only and cached. Terminal OSC messages are
bounded records separate from agent notifications; history replay has no callback
side effects and cannot manufacture agent lifecycle transitions. OSC 0/2 window
titles are kept per live session in `State::terminal_titles` (`terminal-title-v1`),
live-only and display-only; the PTY reader publishes a change at most once a
second and the presence inspector flushes the last one.

Explorer sends a bounded raw listing for each visible directory before Git
ignore checks finish. Explorer watches only visible directories without
recursion and does not run repository status. The later refresh adds ignore
flags for listed entries. The Git view keeps full repository status and a
recursive watch; it computes line counts on the filesystem worker with bounded,
cancellable untracked-file reads.

All project-owned test/package automation is Rust in `crates/xtask`. The native
fixtures use isolated data/config directories and a test-support input/capture
surface. The optional external-browser driver uses a local CDP WebSocket through
tungstenite; no Chromium, Electron, or webview is bundled into the app.


## GUI updates and exit checkpoints

Worker/IPC responses, native exit requests, exit checkpoints and heartbeats run
in `eframe::App::logic`, which is called on repaint requests even when the window
is minimized or hidden. Rendering stays in `App::ui`. Heartbeats pause during the
exit checkpoint so they cannot keep its operation barrier busy. Queued GUI requests carry
the server's response deadline; expired requests are rejected before acting,
preventing a timed-out request from executing when an old UI queue resumes.

Window close, native Quit and Sparkle share the GUI's asynchronous exit
coordinator. An operation barrier applies accepted mutation results and their follow-up work
before the final layout/focus/preference checkpoint. Successful
write acknowledgments permit exit; errors or a deadline restore interaction.
The macOS bridge intercepts `NSApplication.terminate:` while retaining winit's
delegate and calls its original implementation on the main queue after saving.
If that call returns, the process still exits.

Generation-aware services advertise `daemon-generations-v1`. On launch, the app
stages the installed daemon/helper, starts a candidate with creation disabled,
and verifies authenticated generation/build/catalog identity, executable contents
and helper execution. Under the coordination lock it selects the candidate and
marks the previous owner draining. Existing PTYs remain with their original
owner, including unsaved editors. Draining services flush and retire when idle,
even without a GUI. Their executable/helper copies are removed; databases and
history remain. A failed candidate preserves the active service and exposes a
retry in Settings. A candidate that never spawned or whose child exited before
initialization is removed from the registry under coordination and its owner lock;
its private files are removed and its startup log is retained separately. Active
or uncertain owners cannot be discarded. A catalog-active owner that is still
listening is not treated as archived; a Retired mark on that owner is restored
while it remains the serving generation. Newer or incompatible services are not downgraded.

The first migration is different: a legacy daemon keeps serving all live sessions.
Once idle, the GUI checkpoints, requests acknowledged idle shutdown and acquires
the legacy lock. Migration backs up the database, copies historical records and
history, advances the legacy version guard and atomically publishes the catalog.
The original data and backup remain recoverable if import fails. If the legacy
service already exited, the exclusive legacy lock permits reconciling its stale
live records as interrupted in the imported copy. Recorded PIDs are neither
signalled nor adopted, and original records remain in the backup. Generation
services retain shared legacy-lock guards, preventing old executables from
starting a competing legacy daemon. Appearance and navigation paths are unchanged.
Unknown legacy versions and services without safe idle shutdown remain untouched.

An unavailable socket does not establish death. Recovery requires the owner lock
and an absent recorded process; a reused PID is conservatively unavailable.
Only that owner's records become interrupted, and no commands or editors are
rerun. Future sessions use a verified replacement.

**Stop all sessions and restart** remains explicit recovery. It freezes creation,
carries the exact generation and session IDs captured at the GUI confirmation
through the worker and detached helper, and rejects any newly live session before
closing the GUI or sending a stop. It checkpoints/closes the GUI, stops sessions across
owners without force-kill, waits for retirement, and reopens the installation.
Cancellation preserves every owner. Partial failure is reported. The freeze is
released on completion; an absent recovery process permits stale-freeze recovery.
Sparkle Install and Relaunch remains a GUI operation. See `docs/UPDATES.md` for
packaging and signed rollout boundaries.

## Installation and history health

Before starting a daemon, the macOS GUI requires bundled launches to originate
under `/Applications` or the user's `Applications` directory, and rejects disk
image/translocated bundles with native installation instructions. Unbundled
Rust development executables remain supported. Both sibling executables must be
regular files executable by the current user. Packaging sets their mode to 0755.
This does not request Accessibility access or modify user privacy permissions.

Before publishing its socket, the daemon copies its bundled helper into a new,
mode-0700 `.daemon-helper-*` directory under persistent application data. The
complete executable is synced and mode 0500 before its path is used. Each daemon
keeps that exact inode, independent of replacement, renaming or removal of the
original app bundle. Shell cwd hooks use the private path. GUI attachment bridges
also use it when the daemon advertises `stable-helper-v1` and reports it available;
older daemons retain the GUI's bundled attachment bridge. No helper is downloaded
or substituted into an already running daemon. Normal teardown removes the private
directory; startup removes crash leftovers only after obtaining the daemon lock.

Optional snapshot fields `daemon_executable`, `attachment_helper_executable`, and
`attachment_helper_available` report the running daemon's installation and actual
private helper. Each authenticated snapshot refreshes
health before evaluating conditional-snapshot hints, so a helper removal or
permission change invalidates cached health. Status diagnostics show GUI/daemon
versions and the daemon path; live sessions always prevent automatic retirement.

For legacy services, Settings → Updates → Installation lists live sessions with ordinary navigation
back to their tabs. Explicit repair saves the workspace through the GUI service supervisor,
rechecks the observed daemon generation/version/capability and sends only
`ShutdownIfIdle`. After the socket is removed and lock is released it starts the
installed daemon and verifies its new generation and private helper. Concurrent
creation refuses shutdown. Unknown/newer or unsupported daemons are preserved;
the oldest installations get a copyable manual shutdown command scoped to the
GUI's helper/data/runtime paths. Users must finish sessions and fully quit the
GUI before executing it in another terminal; the GUI never sends legacy shutdown.
**Restart session service** is the in-app equivalent for a replaceable live
daemon: it spawns the GUI's sibling helper, not the daemon's private copy.
Logout/login remains an alternative. Legacy missing-helper errors route here even when
the old daemon has no installation-health fields.

The bounded history queue applies backpressure on the dedicated PTY reader,
without holding GUI, parser or state locks. Output bursts are not discarded when
storage temporarily falls behind. Sustained slow storage can slow the producing
terminal process. A disconnected worker or write failure reports actual history
loss and marks the affected session truncated; it does not terminate that session.
A new daemon clears previous runtime health warnings and rechecks its installation;
per-session history-loss flags remain intact across recovery.

Explicit `terminator-hook ctl shutdown --stop-all` performs user-requested cleanup
using existing daemon requests. It requests normal GUI closure, holds `ui.lock`
after the checkpoint completes, records the daemon generation and session set,
then stops those sessions and waits for them to end. Unrelated concurrent sessions,
generation changes and timeouts abort the sequence. Idle shutdown flushes history
and persists state; completion waits for socket removal and daemon lock release.
The command refuses execution inside a managed session and does not force-kill
processes. Unsaved editor buffers are discarded only under the explicit stop-all
option. Normal daemon teardown explicitly removes its private helper directory
before releasing the lock, even when background worker Arcs outlive main.

## Verified idle-shell closure

`close-idle-sessions-v1` gates a daemon-generation-scoped batch request. The GUI
uses one asynchronous coordinator for existing pane/workspace close intents;
editors and mixed editor/terminal tabs retain their existing confirmation flow.
A pending workspace close captures its contents and preserves the view if they
change before the result arrives. Older daemons retain confirmation.

A dedicated terminal-operation lock serializes input admission, automatic terminal
reply admission, agent events, and final idle-close checks. Blocking PTY writes run
outside that lock; an in-flight counter makes idle closure ineligible until they
finish, so a full input buffer cannot block Stop or other panes. The daemon checks
the originally launched shell executable/PID/start time, actual thread waiting state
on macOS, foreground PTY process group, live children, and agent lifecycle. Idle
means the launched shell owns the foreground group and has no descendants; a live
agent, child, or non-shell foreground keeps the Keep-running/Terminate dialog.
Unverifiable inspections keep confirmation. Every target is preflighted before any
signal; each target is rechecked immediately before SIGHUP. Results distinguish
confirmed exits from signals whose exit could not be verified. Partial signalling
cannot be rolled back; the GUI preserves its view and reports outcomes. The GUI
never infers readiness from terminal text. Prompt-hook acknowledgments are not a
close gate; older generated shells may still emit them and the daemon ignores them.

DEC focus-reporting (1004) and alternate-scroll (1007) settings are retained through
vt100 extension callbacks and replayed after the formatted attachment snapshot.
A reset-boundary feeder clears extension modes in stream order on RIS; it does not
create another screen model or infer lifecycle from text. The vendored vt100
parser retains history from scrolling regions that start at the first row,
matching the GUI parser when a TUI keeps a fixed footer. `CSI 3 J` clears history
in stream order without rebuilding the parser or losing later output in the
same read. Attachment snapshots flush all replayed rows into GUI scrollback
before restoring the visible screen. Long-running native
fixtures may opt into rendering while occluded through the test-support build;
normal application occlusion/minimization behavior is preserved.

Terminal file paths and URLs are underlined on hover. Their action menu opens
only after a primary click or a fresh Ctrl/Cmd press over the link. There is no
hover timer. Holding a modifier while moving onto a link, dragging a selection,
and keyboard chords do not request a menu. An open menu keeps its original
target. Copy remains available for selected text and hovered paths.

Browser navigation uses persistent pane IDs (compatible with layout v6); legacy
browser entries receive IDs when loaded. Links, redirects and history navigation
use the same HTTP(S)/local-HTML policy as opening a tab. Closing a pane or its
containing top-level tab destroys its webview. WebKitGTK stores its profile below
the data directory. macOS 14+ uses a named WebKit store whose UUID is saved under
that directory; macOS 12–13 uses nonpersistent private browsing to avoid sharing
the default store. OS-managed macOS store contents are not in the data directory.

Playback has an explicit owning project and is polled from app logic, including
when the GUI is minimized. Switching projects does not change the current
playlist. Hiding the Player view or closing a leftover Player tab does not stop
playback; the GUI exit
path does. Only one audio source plays at a time. Radio uses connection and
per-read timeouts without a total stream deadline; initial output honors saved
volume, including mute. Mini-controls bind to the owning project, not the
selected one. The full Player view fills the main pane between the sidebars (never a popup or workspace tab):
transport, optional EQ, playlist. Spectrum is an FFT of the playback tap (`spectrum-analyzer`). The row stays
reserved at a fixed height. Opening
the player closes leftover Player tabs. EQ sliders are visual only.
Radio mode loads `assets/radio/stations.json` (merged catalogs). Custom stations
persist in ui-preferences. Playlist stacks match Webamp ADD/REM/SEL/MISC/LIST.
Shuffle uses a remaining-track
bag; repeat wraps sequential play and reshuffles the bag.

## GUI service execution and shutdown

`gui_services::Services` replaces the shared sequential GUI worker. One
`async_service::Supervisor` owns a Tokio runtime with two executor threads and a
coordinator thread. Its `JoinSet` continuously reaps completions and panics.
Ordinary operations have IDs, subsystem/resource identity, optional originating
project/tab/session, generation, deadline, and cancellation policy. Admission is
nonblocking: 32 ordinary tasks, 128 queued requests, and 128 completion slots.
Long-lived actors are tracked separately, capped at 16. Replaceable reads cancel
obsolete requests for the same key; accepted mutations remain tracked through
acknowledgment or an explicit uncertain result. Editor mutations also acquire
sorted per-editor locks, so independent editors progress concurrently.

| Work | Application-owned execution bound |
| --- | --- |
| HTTP, IPC, Neovim, timers | Two async executor threads |
| Temporary Git/metadata children | Four concurrent children, serialized by canonical common Git directory |
| File acquisition and directory enumeration | Two native workers |
| Catalog, tokens, configuration and local persistence | One native worker |
| Images, diffs/highlighting, Markdown preparation and FFT | Two native CPU workers |
| Continuous audio decoding/resampling | One native worker |
| Synchronous platform adapters | One native worker |

Each native pool has eight queued slots. Dropping an awaiting future cancels its
queued native call. An executing synchronous library call retains its worker and
occupancy until it returns; no replacement thread is created. Small bounded
protocol messages can be encoded/decoded on the async executor so a stalled image
library cannot monopolize editor control acknowledgments. Large messages use the
CPU pool. Native font/image libraries may themselves perform synchronous reads;
these calls remain confined to the bounded native pool.

Snapshots use a latest-value slot, avoiding a backlog of full state copies.
Mutating completions stay owned until the UI applies their results and any
follow-up jobs. Other actor events use a 32-entry channel; Markdown has eight
result slots. Service results and terminal events each yield after 64 messages or
2 ms between handlers, then request another repaint. No handler can be preempted
mid-call. Diff documents use `Arc`, previous successful previews remain visible
while refreshing, and radio listings/filter results are cached until their inputs
change. Filesystem notifications and selection changes use latest-value channels;
a notification burst becomes a full rescan, with no accumulated path queue.

The optional `terminator-core/async-client` feature retains the synchronous
CLI/daemon APIs. Both clients share owner routing and the redirect allowlist.
Socket framing retains authentication, the 8 MiB frame limit, chunk validation,
capability checks and historical-owner routing. Async snapshot assembly has a
256 MiB decoded ceiling, aggregates at most four owners concurrently, and rejects
an active-owner change during assembly. Older revisions cannot overwrite newer
GUI observations. Only explicit pre-execution redirects are retried; connection
loss after a mutating write is an `UncertainMutation`, never an automatic replay.
Neovim reads validate request IDs and share one response deadline, including the
400 ms Markdown preview limit and blocking-prompt handling.

Temporary subprocesses concurrently drain bounded stdout/stderr and feed stdin.
Cancellation/timeout kills the process group and awaits child reaping, including
inherited-pipe cases. Long user commands (`run_cancellable`: commit, push) get
`SIGINT` first and a 5-second grace before the kill, and keep the end of an
output past its limit instead of failing. External editors and detached recovery helpers have separate
tracked observers and are never killed by that temporary-child policy. Existing
pre-GUI daemon bootstrap/recovery code keeps its session-preserving synchronous
compatibility path; GUI-triggered platform recovery runs on the native adapter.

Quit pauses disposable refreshes, cancels replaceable reads, waits for accepted
mutations and unapplied results, then clones the final checkpoint. Serialization
and writes run off the UI thread. Admission closes after the checkpoint is
accepted. Successful acknowledgments permit exit; the existing 15-second deadline
or a write failure restores interaction and admission. Unknown layout versions
remain read-only. Runtime destruction happens on the coordinator thread, never in
an eframe callback; optional stuck native calls may survive until process exit.
No daemon protocol or persisted layout/configuration format changed.

### Audio pipeline

A reusable async reqwest/Rustls client uses an explicit Hickory resolver. Resolver
configuration and hosts-file loading happen on the native catalog worker.
Compressed chunks are 16 KiB: 14 queued chunks plus one sender and one decoder
chunk fit 256 KiB, excluding HTTP/TLS library buffers. PCM is an `rtrb` ring holding
at most two seconds and capped at 4 MiB. Playback starts after 250 ms of prepared
samples, or EOF for a shorter file. Rodio decodes/resamples only on the native
worker. Prepared samples go directly to CPAL (Rodio's backend): its application
callback only reads rings/atomics and produces samples or silence. This avoids
Rodio's mixer mutex and removes `Sink::clear` from controls. FFT jobs run at most
20 times per second on the CPU pool; obsolete analysis is cancelled.

Stop/switch immediately changes an atomic generation. Old PCM cannot play after
that invalidation. Radio Pause cancels HTTP/buffering; Resume connects to the same
live station. Local Pause retains queued samples, and seeking starts a new decoder
at the requested position. HTTP headers/connect have an eight-second deadline,
startup and individual stalled reads have ten seconds, and healthy streams have
no total lifetime timeout. Transient failures/EOF retry the same station after
1, 2 and 4 seconds, with the budget reset after a sustained healthy interval.
Permanent HTTP/format errors fail without replay. Status is latest-value
Loading/Buffering/Reconnecting/Playing/Paused/Error; playlist ownership, natural
completion, shuffle, repeat and saved volume remain GUI-owned.

### Dependency and diagnostic boundaries

Application source checks reject `spawn_blocking`, `block_in_place`, `tokio::fs`,
threaded Tokio DNS lookup, reqwest blocking clients, and SyncIoBridge. The resolved
Tokio feature graph does not enable `fs`; reqwest multipart, blocking, and stream
file adapters are disabled. Source checking does not establish transitive safety:
reqwest 0.13.5/Hickory 0.26.3 initialization, CPAL 0.17.3, Rodio 0.22.2, rtrb
0.4.0, and rfd 0.17 call paths were inspected separately. HTTP/DNS libraries own
internal async tasks; CPAL owns audio-device callbacks, notify owns OS watcher
threads, rfd owns native dialog dispatch, and terminal/windowing frameworks retain
their existing threads. These are separate from application worker limits.

Authenticated GUI snapshots expose task/queue counts, required mutations, oldest
operation age, native pool occupancy, child count and maximum UI result-processing
time. Test-support snapshots additionally expose audio generations and active
pipeline counts. They contain no tokens, document text, or stream URLs. The
fixture-only player control is rejected by ordinary builds and requires an
explicit fixture flag plus loopback HTTP in test builds.

Fixture daemons additionally validate that their data/runtime paths match their
registered generation before accessing the shared catalog. Development harnesses
clear all inherited `TERMINATOR_*` routing before applying isolated overrides.
Client observation ordering is an in-memory-only field excluded from serde;
it does not change the daemon protocol or stored state. Unavailable owners retain
last-observed records while their health error is updated.

Focus heartbeats tolerate failures of non-active owners so an older missing
runtime token cannot block healthy owners. Active-owner heartbeat failures and
explicit history mutations still report errors. If an older owner has neither
working IPC nor a readable saved store, snapshots retain its registration and
health error with an unavailable inventory. The active owner's unreadable store
still fails the snapshot. These fallback reads do not create tokens, replace
databases, retire owners, or stop sessions.

The Installation list shows the active owner, owners with live sessions, and
draining owners with a current error. Empty historical entries are hidden.
An unavailable owner with no readable session count shows “session status
unavailable” instead of claiming it has no live sessions.
