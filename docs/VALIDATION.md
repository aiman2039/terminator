# Validation evidence — 2026-09-08

## Linux archive auto-update and iPhone QR pairing — 2026-12-26

- Linux release archives verify the exact GitHub release asset URL and its
  SHA-256 against `SHA256SUMS.txt`, stage the extracted tarball on a worker,
  then atomically exchange the install folder after the exit checkpoint and
  relaunch; package-manager, unwritable, skipped-version and disabled-update
  installs do not auto-install. Tests cover archive-install detection, staged
  replacement, traversal/symlink/permission sanitization, URL and checksum
  parsing, atomic directory exchange and the portable asset suffix.
- Settings → Notifications → iPhone app defaults its relay URL to
  `wss://terminator-relay.cyberdyne-systems.si`. The iPhone QR scanner now
  reports any scanned QR so a wrong code (for example the Phone page QR that
  encodes only its 6-digit code) shows an explanation instead of being ignored,
  and the Pair screen names the iPhone app section.
- Not run: `cargo fmt`, clippy, workspace tests, a real Linux archive update
  (no Rust toolchain on this machine), Xcode build or a real iPhone scan.

## Linux middle-click PRIMARY paste — 2026-12-26

- Middle-click paste reads the PRIMARY selection in a platform worker
  (`clipboard::read_primary`), is blocked in copy/hints mode and for
  mouse-reporting apps, and follows broadcast paste delivery.
- Unit regressions added for the worker job, key-mode/mouse-mode gates,
  broadcast delivery, and CRLF/empty selection text.
- Not run: `cargo fmt`, clippy and tests (no Rust toolchain on this machine);
  a real middle click in the GUI was not exercised here.

## iPhone chat send, tables and Peek — 2026-12-26

- Cause of unsent chat messages: `relay-audit.log` and the conversation files
  show that each send with Enter arrived within a second. Those sent while the
  agent worked had no Enter and waited for one in the terminal.
- `cargo xtask phone-e2e` without its permission step passed, with a new step:
  Enter while the agent works, nothing typed at a permission prompt. The
  permission step gets no answer to Allow (10 s); the same on `master` before
  this change, cause not known.
- Tables and bold links: messages that showed wrong were rendered on macOS with
  the app's own views, before and after. The new Swift tests for tables, links
  and Peek size passed on macOS.
- The iPhone app and its tests compile for the simulator. Not run: the app and
  its full tests (no simulator runtime here), a pinch in Peek, a real iPhone.

## Agent swarm start, screens and OpenCode models — 2026-12-26

- Cause of the reported failure: all six workers ended with `sh: claude:
  command not found`. The runner had the PATH of a desktop app, and `claude`
  was in `~/.local/bin`.
- `cargo xtask gui swarm` starts a real swarm runner with that short PATH and a
  fake `claude` in `~/.local/bin`: the runner finds it, and the card shows the
  agent's own error. The captures of the form, board, task thread and sidebar
  row were read at 1440x900 and 900x650.
- With the old form height, or without the scroll to an opened task, the
  screen tests failed.
- OpenCode 2.6.5: the main screen rejects `--model`; `opencode mini --model
  provider/model --prompt …` starts and stays open.
- Not tested: a swarm with real agents, a full swarm with OpenCode, Linux.

## Terminal link clicks and rust-analyzer tests — 2026-12-24

- Workspace on macOS arm64: format, `sarah`, Clippy with both feature sets,
  4,264 workspace tests and 131 `egui_term` tests passed. With the old
  behavior put back, the new regression tests failed.
- `cargo xtask gui hover-menu` passed.
- Computer use on an isolated app with real Neovim (`mouse=a`): a plain click
  on a path opened no menu; Cmd+click opened the file menu for
  `src/main.rs:2`; Cmd+click on a Markdown web link opened the menu for its
  URL; Ctrl+C with the pointer on a path reached Neovim.
- The native editor showed a Rust type error on its line and in the status bar.
- `live_rust_analyzer_diagnostics` and
  `live_rust_analyzer_checks_again_after_a_save` failed because a user-level
  `rust-analyzer.toml` replaced the check command with a program that was not
  installed. The tests now ignore that file, and both pass.
- Not tested: Linux, a real agent TUI, and a real click on a `mailto:` link
  (a unit test covers it).

## Linux packages in releases — 2026-12-23

- Built `.deb` and `.rpm` files with the package builder from the published
  v0.233.0 Linux archives, then installed them without recommended packages in
  clean containers. The GUI ran on Xvfb with software rendering.
- ARM64: Ubuntu 24.04, Debian 13 and Fedora 45 passed install, GUI start,
  install beside the `terminator` emulator package, and removal.
- x86-64: Ubuntu 24.04 passed install and library checks (GUI not started).
- Faults found and fixed: no `libxkbcommon-x11-0` requirement (the GUI stopped
  at start on X11), no glibc version requirement, Fedora-only `.rpm`
  requirement names, and `/usr/lib/terminator-workspace` left after `.rpm`
  removal.
- Not tested: the x86-64 `.rpm`, a real desktop, Wayland, RHEL, and the changed
  release workflow on GitHub.
## Security fixes, attention UX, agent models and remote workers — 2026-12-23

- Workspace on macOS arm64: `cargo fmt --check`, `sarah`, `cargo clippy
  --workspace --all-targets --all-features -- -D warnings`, and `cargo test
  --workspace --all-features` passed (4,237 tests).
  `live_rust_analyzer_diagnostics` and
  `live_rust_analyzer_checks_again_after_a_save` failed (no diagnostics
  arrive); both also failed without the desktop and model changes.
- Relay: type check and 79 tests passed.
- OpenSSH fixture (Docker): remote agents behind ProxyJump and ProxyCommand,
  and one swarm with two fixture agents on one host. Each task arrived once.
- iPhone: 265 core tests ran on macOS, and the sources were type-checked for
  Mac Catalyst with stand-ins. No iOS build and no device check yet.
- Native windows: 23 of 24 `cargo xtask gui all` cases passed. `diff-hunks`
  timed out after `diff-edit-save`; it also times out on `ae90b825`.
  `cargo xtask gui feature-review` now also shows the update chip, What's
  New, the clear scrollback question, Reply on an inbox card, the New swarm
  form and the remote agents page.
- One of these window runs stopped for more than 10 s at start (egui
  debug lock timeout, "Service task panicked"). It did not occur again and
  its cause is not known.
- Not checked: real agents in a remote swarm or flow, Teleport, the live
  relay and APNs, `phone-e2e`, Linux and Windows.

## Formal verification additions — 2026-12-19

- Added `docs/formal/PermissionGate.tla` + `PermissionGate.cfg` (TLC: 19,645
  distinct states, 0 errors) and proptest/bounded-model checks of the real
  permission gate in `crates/daemon/src/relay/gate_properties.rs`.
- Added proptest security properties for signed relay control frames and
  pairing (`crates/relay-proto/tests/formal.rs`), zip entry paths
  (`crates/plugins/src/zip_path_properties.rs`) and flow graph run order
  (`crates/core/src/flow/graph_properties.rs`).
- Local validation: targeted `cargo test` for all four new suites and
  `cargo clippy -p terminator-relay-proto -p terminator-plugins -p
  terminator-core -p terminator-daemon --all-targets --all-features --locked
  -- -D warnings` passed.

## Final security hardening — 2026-12-19

- Added `terminator_core::secret_file` (`O_NOFOLLOW`, descriptor `fstat`,
  owner/regular checks, `fchmod` of group/other bits, exclusive `0600`
  creates) and used it for the relay identity, device store, audit log and
  phone-page pairing devices (including the pairing lock file). Tests cover
  symlink refusal, permissive-file tightening and non-regular files.
- Desktop pairing link copy uses macOS concealed/transient pasteboard types
  and clears the clipboard at pairing end or expiry only when its change
  count still matches; Settings-closed status polling handles earlier ends.
- `hosts_info` now caps rows and label lengths, strips controls, BiDi/Cf and
  separator characters, fits combined generations into one relay frame, and
  `send_message` logs and returns an error for oversized messages.
- Review sessions are refused by terminal and chat opens (`not_found`).
- iOS Forget pairing clears APNs on a live RPC with a short timeout before
  disconnect, deletes per-computer pins, and Settings flushes the last-host
  push clear before disconnect.
- Transcript tail opens with `O_NOFOLLOW` and a regular-file check; relay APNs
  fetch uses `AbortSignal.timeout`.
- Release scripts always `npm ci`; iOS build/release/CI trust the pinned
  SwiftTerm plugin fingerprint through `scripts/ios-trust-plugins.sh` and no
  longer pass `-skipPackagePluginValidation`.
- Local validation: `cargo fmt --all --check`, `cargo clippy --workspace
  --all-targets --all-features --locked -- -D warnings`, `cargo test
  --workspace --all-features --locked`, relay `npm test` (56 passed after
  merging #397) and `npm run typecheck`, `shellcheck` on changed scripts,
  `actionlint` on `ios.yml`, trust-script idempotence check, and an iOS
  simulator `xcodebuild build-for-testing` without
  `-skipPackagePluginValidation` after rebuilding `RelayCore` (TEST BUILD
  SUCCEEDED; simulator runtime not installed, so Swift tests were compiled
  but not run). Merged #397 hardening changes and kept these fixes.

## iOS cache hardening and secret scoping — 2026-12-19

- Added `s3-prefix` and `read-only` inputs to `.github/actions/kache` and
  `.github/actions/kache-save`. Read-only mode writes `remote_readonly = true`
  to the kache config, sets `KACHE_REMOTE_READONLY=1`, and never writes the
  protected-push `BASH_ENV` identity or saves. R2/App Store Connect secrets
  remain scoped to their kache/archive steps; the Release TestFlight job no
  longer has job-level App Store Connect env, writes the `.p8` key only for the
  archive step, removes it afterward, and saves kache only on trusted refs.
- iOS CI kache uses prefix/namespace `ios-ci` in the shared R2 bucket. Trusted
  `master` pushes may fall back to shared `KACHE_*`/`R2_*` secrets; pull
  request jobs use only optional `IOS_KACHE_*`/`IOS_R2_*` secrets (read-only
  key recommended) and otherwise skip kache and keep the rust-cache fallback.
  Owner-authored PRs run read-only; only trusted `master` push saves. External
  PR jobs stay guarded by the repository owner check.
- Local validation: Ruby YAML parse passed for changed workflow/action files;
  `actionlint` passed for `ios.yml`; a lint copy of `release.yaml` without the
  pre-existing `parallel` wrapper passed; `shellcheck`, `bash -n`, and
  `git diff --check` passed. No hosted run was triggered.

## iOS cache and kache additions — 2026-12-19

- Added kache to the trusted Release `ios-testflight` job only, with manifest
  namespace `ios-testflight` and the existing R2 secret inputs; the composite
  action falls back to a plain build when the secrets are absent. The pull
  request iOS workflow keeps no R2 secrets and never uses the kache write
  policy override.
- Added a hash-keyed RelayCore output cache (`RelayCore.xcframework` and
  `RelayCoreGenerated`) that skips the Rust toolchain and Cargo work on an exact
  hit, with saves only on `master`. Its key includes Xcode/SDK version, xtask
  manifest/main/harness files, and the relay-proto sources. Extended the SwiftPM
  cache with the SwiftPM metadata directory and included the Xcode version in
  its key and restore prefix. The iOS job also skips automatic `pull_request`
  runs unless the PR author is the repository owner; external PR checks need a
  maintainer `workflow_dispatch` or trusted branch validation.
- Local validation: `actionlint` passed for `ios.yml`; a lint copy of
  `release.yaml` without the pre-existing `parallel` wrapper passed;
  `shellcheck`, `bash -n`, `cargo fmt --all --check`, and `git diff --check`
  passed. No hosted run was triggered.

## Workflow security hardening and owner override — 2026-12-18

- Added `.github/CODEOWNERS`; pinned all third-party actions to full commits;
  pinned `socketsecurity==2.16.8`; removed `secrets: inherit` and declared
  explicit secrets per reusable workflow; scoped R2 credentials to kache action
  inputs and container build steps; escaped TOML strings in kache config
  generation and rejected space-containing Docker paths; set
  `persist-credentials: false` on the Homebrew tap checkout and pushed with an
  askpass helper; restricted Release to the default branch and tags.
- GitHub settings applied with `gh api`: secret scanning and push protection
  enabled; Actions restricted to selected actions; SHA pinning is enforced by the pinned workflows and the repository setting was left off because the live release run used old unpinned refs;
  rulesets protect `master` (deletion, non-fast-forward, PR/code-owner review)
  and `v*` tags (deletion, non-fast-forward) with a repository-admin bypass;
  `production-release` has no manual reviewers and deployment policies for
  `master` and `v*` tags. R2/Apple/Homebrew secret values were not moved because the API
  cannot read existing secret values.
- Local validation: Ruby YAML parse passed for all workflows and actions;
  `actionlint` passed for `windows-checks.yaml`, `security.yaml`,
  `scorecard.yaml`, and `ios.yml` and still reports the pre-existing
  `parallel` steps in `ci.yaml`/`release.yaml`; `shellcheck` and `bash -n`
  passed for scripts/actions. No hosted run was triggered.

## Kache migration with trusted release write override — 2026-12-18

- Replaced sccache with kache v2.5.1 via `.github/actions/kache` and
  `.github/actions/kache-save`, keeping the existing `KACHE_BUCKET`,
  `KACHE_ENDPOINT`, and `R2_*` secret names. Remote objects use the
  `terminator` prefix and one manifest/shard namespace per job variant.
- Kache's GitHub policy treats `workflow_dispatch` as read-only. GitHub's runner
  ignores workflow/env overrides of reserved `GITHUB_*` variables, so the
  composite action writes a job `BASH_ENV` and prefixes kache commands with
  `GITHUB_EVENT_NAME=push`, `GITHUB_REF_TYPE=branch`, and
  `GITHUB_REF_PROTECTED=true`. This applies only to the trusted release-gated
  workflows.
- Portable and Linux-release-check containers mount kache, `kache-engine`, and
  a generated remote config via `scripts/kache-docker-args.sh`, then save the
  manifest, push, and drain the container daemon.
- Local validation: Ruby YAML parse passed for changed workflows/actions;
  `bash -n` and `shellcheck` passed for action scripts and Docker helper
  scripts; `scripts/kache-docker-args.sh` generated the expected config and
  Docker arguments with fake binaries; `actionlint` passed for
  `windows-checks.yaml` and still reports only the pre-existing `parallel`
  steps in `ci.yaml`/`release.yaml`; `git diff --check` passed. No hosted run
  was triggered.

## Release checks split and non-blocking Windows checks — 2026-12-18

- `.github/workflows/ci.yaml` splits `checks` into parallel `clippy` and
  `tests` jobs per OS (macOS and Linux). Windows checks moved to
  `.github/workflows/windows-checks.yaml` (also split into `clippy` and
  `tests`), called by `release.yaml` with `needs: prepare` only;
  `upload-draft`, `publish`, and `homebrew` do not wait for it.
- Only the Clippy job per OS saves the shared `dev-<os>` Cargo cache; test
  and fixture jobs restore it with `save-if: false`.
- Local validation: Ruby YAML parse confirmed job sets and the release `needs`
  graph; `actionlint` passed for `windows-checks.yaml` and `git diff --check`
  passed. `actionlint` still reports the pre-existing `parallel` steps in
  `ci.yaml` and `release.yaml`. No hosted run was triggered from this
  checkout.

## iPhone relay end to end without an iPhone (`cargo xtask phone-e2e`) — 2026-12-16

- Setup: `npm ci` in `relay/`, `cargo build --workspace --bins`, then
  `cargo xtask phone-e2e --dir <short temp dir> --runs 2`. Real processes:
  `wrangler dev --local` (Workers runtime and Durable Objects on
  `127.0.0.1`, fresh `--persist-to` state, no account, no deploy, no APNs
  secrets), an isolated debug daemon (`TERMINATOR_DATA_DIR`, `HOME` and
  `CODEX_HOME` in the temp folder, `TERMINATOR_NO_NOTIFICATIONS=1`,
  `TERMINATOR_RELAY_DEV_LOOPBACK=1`) and a software phone built on
  `relay-proto` (P-256 key in memory in place of the Secure Enclave; no
  Face ID). Fake agents are `awk` processes that send one fixture Claude Code
  hook payload through `terminator-hook event claude`, then run `cat -uv` on
  a raw TTY so each typed key shows on the screen (`Request::Screen`).
- Passed five times in a row (`--runs 2`, then `--runs 3`; 16 to 18 s
  each), with no process or temp folder left over:
  pairing (QR secret, same 6-digit code on both sides, a wrong code refused,
  Approve over IPC, `paired` push key, device hello); `list` with
  `permission-reply-v1` and `remote-terminal-v1`; Peek; Allow types exactly
  `1`, a second answer is `stale`; Allow after PTY input is `stale` and types
  nothing; Deny types exactly Esc; scope Notices refuses `term_open`; scope
  View opens with a signed `auth`, gets snapshot start/end and live `echo`
  output, and refuses keys and paste; scope Control keys reach the shell and
  a paste runs no command; `term_resize` works with no desktop pane and is
  `size_owned` while a desktop attach exists; `chat_open` reads the fixture
  conversation found by the hook-reported session id, `chat_send` without
  submit types no Enter and a stale state types nothing; a relay
  `push_failed` keeps the connection; `relay-audit.log` has opens and no
  typed text; Revoke closes the phone socket with 4001, ends every stream,
  and the next device hello gets `unknown_device`.
- Bugs found and fixed: (1) a `PermissionRequest` hook closed its socket
  right after the write; on macOS the daemon sometimes never accepted the
  connection and the event was lost with no error (about one prompt in
  five here). The hook now waits for the daemon's reply, at most 250 ms
  (`hook_ack`). (2) A relay error after `ok` (`push_failed` with no APNs
  secrets or a refused push) set the status to Connecting and hid online
  devices although the socket stayed open; it now stays Connected with the
  error shown. Focused unit tests cover both.
- Not tested: the iOS app itself (no Xcode), Secure Enclave and Face ID,
  real APNs delivery, the deployed Cloudflare relay over `wss://`, the GUI
  pairing flow (`terminator-hook relay pair` needs a typed `y`; the test
  approves over IPC with the same code).

## iPhone app: terminal, chat and many computers — 2026-12-16

- Swift Core (SwiftPM package over `ios/TerminatorRemote/Core`,
  `ios/Shared` and `ios/Tests`, macOS Command Line Tools, Swift Testing):
  76 tests in 18 suites pass. They cover the open signature and `0x01` /
  `0x02` frames against the Rust vectors, offsets, acks every 64 KiB or
  250 ms, resume overlap and gap resync, pause, key coalescing with a
  growing `seq`, key bar bytes, resize only in control without a desktop,
  chat turns replaced by index, submit only while the agent waits or is
  done, one pairing and push secret set per computer (room), migration of
  the old single pairing, and push routing by `r`.
- Relay (`relay/`, vitest): 45 tests pass, with the new per-role frame
  and byte budgets and the `r` field in APNs bodies.
- Not verified: an Xcode or device build (no iOS SDK here), so
  `TerminalHost.swift` (SwiftTerm) and `App/` are not compiled; the SwiftUI
  views were only type-checked on macOS against small shims. No live relay,
  APNs or Face ID run.

## iPhone terminal access, full control (`remote-terminal-v1`) — 2026-12-16

- Daemon (fake relay + fixture daemon, `relay::tests::control`): a second
  control open gets `busy`, `take` makes the first stream a viewer
  (`term_mode`) and its keys are dropped; keys go once and in `seq` order
  and at most 50 frames a second; a View stream types nothing and gets
  `forbidden` for paste and create; a paste loses the end marker and
  trailing line ends, is bracketed only after the program asks (`?2004h`),
  and never ends with Enter; resize is `size_owned` while a desktop pane is
  attached and the PTY keeps 24x80; without one the phone resizes and gets
  `term_size` with owner `phone`; `term_create` needs a local project; a
  chat send without submit types one line without Enter, with submit adds
  one CR; a stale state types nothing and submit is refused while running;
  the audit log has `paste` and `chat_send` but no typed text. All 47
  `relay::` tests pass.
- GUI: PHONE pane chip shares the broadcast chip painter (scale tokens).
- Not verified: a real `term_create` shell from the phone, a live relay,
  the iPhone app on a device, the PHONE chip on screen.

## iPhone terminal access, view phase (`remote-terminal-v1`) — 2026-12-16

- Protocol (`relay-proto`, unit): an open signature verifies only for the
  same device key, Noise hash, session, mode, kind and counter; the largest
  output frame fits one transport message; JSON, `0x01` and `0x02` are told
  apart by the first byte; paste text loses escapes and the end marker and
  gets no Enter; old responses decode. Fixed vectors added to
  `testdata/vectors.json` (`term_*`).
- Daemon (fake relay + fixture daemon, `relay::tests::terminal`, `chat`):
  terminal ops refused without the computer switch and with the Notices
  scope; View streams the attach snapshot, then output with its offset, and
  never resizes or types; reused counter, wrong `h` and wrong key give
  `auth`; a scope downgrade and a revoke end the stream at once and the audit
  log has no screen text; 4 MiB of output with a phone that never reads
  goes through the PTY reader path at once and the phone gets a resync;
  resume replays from an offset or resyncs, and a wrong token is refused; a
  parked stream ends after 120 s; a chat opens only with a hook-reported id
  and reads a fixture Codex rollout, and its reader thread ends on close.
- Tap, flow and audit units: a full or busy tap drops and asks for a resync
  and never waits; batching and the echo path; the 256 KiB window; the audit
  file is 0600, rotates and keeps 50 lines.
- Not verified: a live relay, the iPhone app on a device, the GUI header
  chip and Settings rows on screen.

## Agent hook controls — 2026-12-16

All 16 selected app tests and 36 integration crate tests passed. The new
tests check one sample event per selected agent and the order of hook
updates and status checks. The installer tests use temporary files.
Native button clicks, desktop delivery and live agent hooks were not tested.

## Run flow review and run tab — 2026-12-13

- The review uses the saved flow and the supplied inputs. The tests check
  invalid files, unknown inputs and the choice of terminal or background
  mode. The review cannot verify the agent account's permissions.
- Native egui tests draw a narrow approval view and a wide failure view.
  They check the previous step's report, the failure reason, elapsed time,
  Retry, and the controls available after the run ends. Restoring the run
  tab (layout v16) sends no commands.
- History tests check project and flow filters. A result preview reads up
  to 8 KiB. Git links show the current checkout, which can include changes
  from other work.
- All 18 checks in `target/debug/xtask integration --only flows` passed
  with an isolated daemon and test agents. These checks do not exercise
  live provider accounts or mouse input in a desktop window.

## Flow workers: parallel limit, racer questions, Agent track — 2026-12-09

- Unit tests: a ready step waits for a slot and a gate uses none, `flow
  limit` on a live run, the step time limit, Retry clears racer files, a
  racer key is not a step ID, an answer goes to the racer that asked
  (`terminator-hook` `control::flow::limit_tests`); lanes, lane pits, the
  shared pit, a gate in its lane, one lane per racer, the page text, the
  limit click that writes only the `limit` file (`terminator`
  `flows::track_tests`).
- `cargo run -p xtask -- integration --only flows` (real PTYs, isolated
  daemon): with `--max-parallel 1` one of three steps runs and the others
  say "limit 1"; `flow limit RUN 0` is refused; `flow limit RUN 2` starts
  one more step. In a race of two, each racer's `flow ask` gets its own
  answer; a pick gate refuses a plain approve; the step after the pick
  runs in the winner's worktree, reads its mailbox message and proposes a
  step that runs.
- Found by that test and corrected: the step after a pick gate started in
  the main checkout, not in the winner's worktree.
- Native check (`scripts/debug-local.sh`, isolated data folder, computer
  use): the gauge button of the Flows tool window opens the Agent track
  page; a failed step shows its lane, the limit, the pit and the events,
  and a long failure note takes two rows.
- Hook events of an isolated installation: with the installed hook
  command (fixed `--data-dir` of the installed app), Claude Code in a
  terminal of the isolated daemon gave no agent record, so a flow step
  failed with "No agent hook report". With the corrected
  `terminator-hook` and the same arguments, the isolated daemon shows the
  `claude` record (`ctl agents`). Unit test:
  `hook_event::identity_tests::terminal_of_another_installation_reports_to_its_own_daemon`.
- Flows, tasks and launch layouts run without the trust question; a
  project marked not trusted is refused (unit tests, and the real-PTY
  flow case with a saved "not trusted" answer).
- Image preview limits are 256 MiB, 128 megapixels and 768 MiB decode
  memory; a 24-megapixel PNG shows scaled down (unit test).
- Step prompt in the agent command: the runner types
  `COMMAND "$(cat RUN/prompts/STEP.txt)"`, so the agent starts with its
  prompt and nothing waits for a hook report before the prompt. Real-PTY
  check (`cargo xtask integration --only flows`, all 18 cases pass): the
  fixture agent gets its prompt, with the flow rules before it, as the
  last argument of `sh -c`. Unit test:
  `wait::tests::prompt_is_the_last_argument_of_the_agent_command`.
- Claude Code step with a prompt runs as `claude -p` (unit test
  `claude_step_with_a_prompt_runs_without_its_interactive_screen`). Live
  check with a real Claude Code session in a terminal of the isolated
  daemon (`claude -p --settings <hooks of the debug hook program> '…'`):
  the answer printed, the process ended, and `ctl wait --state any-stop`
  gave `completed` from the Stop hook. A flow run in the isolated GUI
  showed that the step still failed with "No agent hook report", because
  the installed hook command sent the events to the installed daemon.
  The headless step now ends by its own report when its process ends
  (`flow report … --exit`) and waits for no hook. Real-PTY case (in
  `cargo xtask integration --only flows`): a program named `claude` that
  sends no hook event gets `-p`, runs its prompt, and its step ends as
  done. Not checked: a full flow run with a real agent, and Codex.
- Claude Code steps with a prompt now run as background processes of
  the runner with no terminal (`claude -p --output-format json`), and
  the `--exit` report above is gone. Unit tests: `flow::job::tests`
  (session ID, tokens and cost from the agent's JSON result; no numbers
  without one). Real-process case in `cargo xtask integration --only
  flows` (18 cases pass): the fake `claude` step has no session, ends
  as done, and its state has `job.agent_session` and `job.input_tokens`.
  Live check with real Claude Code in the isolated daemon (`flow run`
  of a one-step flow, prompt "Answer with the one word: pong"): no
  terminal opened, the step ended as done in 3 s, `jobs/say.md` held
  the answer, and `flow status` showed the session ID, 27343 input
  tokens, 4 output tokens and cost 66805 (millionths of a dollar).
  Checks: clippy, `cargo test --workspace` and `sh scripts/check.sh
  sarah` passed. Not checked: a job racer with real Claude Code, the
  stop of a live job by Cancel or the step time limit, and the new
  Agent track buttons in the native GUI.
- Run flow… in the GUI starts the runner as a detached background
  process with no terminal (`flows/launch.rs`: own session, arguments as
  whole words, output to `$data/flow-logs/RUN.log` until the run folder
  has a state file). Unit tests: `flows::launch::tests` (a real `sh`
  that makes the run folder starts; one that ends first gives its last
  line as the error), `run_flow_starts_nothing_for_a_project_marked_not_trusted`,
  `run_starts_the_runner_in_the_background_with_no_terminal` (no
  terminal job, nothing typed, one runner). Checks: clippy, `cargo test
  --workspace` and `sh scripts/check.sh sarah` passed. Not checked: a
  Run click in the native GUI, and a run that continues after the GUI
  closes.
- The Agent track is a workspace tab (`DocumentKind::Track`, layout
  v15): it round-trips, a second open shows the same tab, and layout v16
  is refused (unit tests). The Track stripe button opens it and changes
  no sidebar; saved preferences get the left pin one time. Native check
  in the isolated debug GUI: the Track button opened the "Agent track"
  tab with the run's lane, and the tab stayed in the tab strip after a
  click on a terminal tab.

## Flow gate options, branches and loops — 2026-11-19

- Unit tests: strict `options`, `when`, `loop_to`/`max_rounds` checks,
  skip propagation, loop rounds and retry in a round (`terminator-core`
  `flow::branch_tests`); the runner's option answer, skips and loop
  (`terminator-hook` `control::flow::gates_tests`); option buttons, the
  written `option:NAME` answer, skipped and round words (`terminator`
  `flows::gates_tests`); the editor round trip, error fields, plan text and
  card chips (`flows::editor::branch_tests`).
- `cargo run -p xtask -- integration --only flows` (real PTYs, isolated
  daemon): a gate with options refuses a plain approve and an unknown
  option; "rework" starts `build` round 2 in a new terminal; "ship" runs
  `release`, skips `fix` and the run ends as done; a loop that always
  reworks ends after its last round with `release` skipped.
- Native screenshots (isolated data dir, real `flow run`): option buttons
  on the gate card, in the run strip and in the Flows tool window; a
  skipped step; a loop in round 2 of 3 with its dashed wire.

## Flow run inputs, Retry and stall badge — 2026-11-19

- Unit tests: input parsing, placeholders and shell quoting
  (`terminator-core` `flow::inputs_tests`; one real `sh` run checks that
  values with quotes, `$(…)`, backticks and globs stay one plain word in
  plain, double-quoted, single-quoted and `$(…)` places); retry state and
  refusals (`retry_starts_a_new_attempt_and_resets_the_steps_after_it`,
  `retry_is_refused_unless_the_runner_lives_and_the_step_failed`); the held
  runner (`terminator-hook` `control::flow::retry_tests`); the GUI form,
  Retry and the stall badge (`terminator` `flows::retry_tests`,
  `run_of_a_flow_with_inputs_opens_the_form_and_types_nothing_before_its_run`).
- `cargo run -p xtask -- integration --only flows` (real PTYs, isolated
  daemon): a missing or unknown `--set` refuses the run with no run folder
  and no terminal; a failed step waits, `flow retry` starts attempt 2 in a
  new terminal, the old terminal stays, a value with shell syntax arrives
  as text and runs nothing, and the run ends as done.
- Native screenshots (isolated data dir, real `flow run --set issue=42`):
  the Run inputs form, the run row and strip with `branch=main · issue=42`,
  Retry on failed cards and rows with "attempt 2", "exited (no report)" and
  "no activity 2 min".

## Flows (agent orchestration) — 2026-11-18

- Unit tests: the strict file format, the step order and the run state
  (`terminator-core` `flow::tests`); the runner's step rules, the trust
  gate, the agent commands and the MCP limits (`terminator-hook`
  `control::flow`); Run flow… and the tool window's pure parts
  (`terminator` `flows::tests`, for example
  `run_flow_types_nothing_before_trust`).
- Real PTY, isolated daemon (`TERMINATOR_DATA_DIR` under `/tmp`), no GUI:
  three runs with `terminator-hook flow run`. Two parallel steps, a prompt
  sent after the first hook report, a gate with `flow approve`, a refused
  early approve, `flow cancel`, a refused run with no trust answer, a shell
  step that ended by `flow report done`, a step that read `flow context`,
  asked with `flow ask` and got the `flow answer` text, and a step that
  stopped the run with `flow report failed`.
- The agent in those runs was a fixture: `terminator-hook emit` with
  normalized hook events. No real agent (Claude Code, Codex) ran.
- The first real run found that the daemon removes an ended shell with its
  exit code. An ended terminal thus never ends a step as done; only a hook
  report or `flow report` does
  (`ended_terminal_never_ends_a_step_as_done`).
- `cargo xtask integration --only flows` (new `--only` option) repeats the
  real-PTY checks: trust gate, shell report, gate, handoff note in
  `flow context`, ask and answer, and the fixture agent's prompt. Its first
  runs found a second defect: a step's command could run before the state
  file had the terminal's session, so `flow context` and `flow ask` did not
  find their step. The runner now saves the session before it types the
  command.
- Native GUI, isolated daemon, macOS: the Flows tool window (opened from
  the saved `tool` preference) showed a run from `terminator-hook flow
  run`: the step rows, the gate question with Approve and Reject, and
  "done" after the approve. Checked on two window screenshots. The approve
  came from the CLI. A second run in a Git project had a `worktree` step:
  the step ran in the new `terminator-flowcheck` checkout, and the window
  showed its result note and the next step's question with the Answer
  field and Send.
- Live providers, real PTY, isolated daemon, macOS: Claude Code 2.1.327
  and Codex 0.170.0 as flow steps. The hooks came from fixture files
  (`claude --settings FILE`, `codex -c hooks...`), because the installed
  hooks name the live data folder; no user agent configuration changed.
  - Claude Code: in a folder with no Claude trust, its trust question
    showed and the runner sent nothing (no hook report), as designed. In a
    trusted folder the start report came, the prompt was typed 2 seconds
    later, and the Stop hook ended the step as done.
  - Defect found: the runner sent the prompt and Enter in one write.
    Claude Code took that as a paste and the Enter became a line break, so
    the prompt was not submitted. The runner now sends Enter in a second
    write, 300 ms later. After that, the Claude step ran with no manual
    help (twice).
  - Codex reports no hook at its start, only after its first prompt, so a
    separate `prompt` is never sent. With the prompt in the command
    (`codex "..."`), the Stop hook ended the step as done with no manual
    help. The runner's time-out message and the format notes now say this.
  - A final run had both: a Claude step with `prompt`, then a Codex step
    with the prompt in its command. Both ended as done, and both wrote
    their files.
- `terminator-hook ctl send TEXT --enter` (also the MCP `send` tool with
  `enter` and the `inbox` reply, which use it) had the same one-write
  defect. It now sends Enter in a second write, through the function the
  flow runner uses (`send_with_enter_never_puts_text_and_enter_in_one_write`).
  Live check: one `ctl send PROMPT --enter` to real Claude Code 2.1.327
  submitted the prompt, the hook state reached completed, and the file was
  written. The GUI's Paste and send was read, not changed or run: it sends
  Enter as its own write after a bracketed paste.
- The new-tab menu has a Flows section: Run flow… and Show flows. A run
  from Run flow… also shows the Flows tool window. Paint and action tests:
  `new_tab_menu_has_the_flow_rows`,
  `flows_tool_window_shows_after_a_run_and_from_the_menu_action`,
  `flows_panel_shows_a_gate_with_approve_and_a_question_with_send`. The
  native build ran in an isolated GUI and its Flows window showed a run
  with a gate; the menu itself was not opened there (no reliable
  synthetic click). A window that is behind other windows gives an old
  frame to `screencapture`; `ctl window focus` first gives a new one.
- Native flow editor (a workspace tab, `Tab::Document` with
  `DocumentKind::Flow`, layout v14; `egui-snarl` node graph; replaces the
  Excalidraw drawn flows, which are removed): unit tests in
  `flows::editor::tests` (graph and file give the same flow both ways,
  wires are `needs`, a new flow writes nothing until Save and replaces no
  file, a wrong graph shows the error and writes nothing, a closed tab
  keeps a flow with changes and drops a clean one, a wrong file shows its
  error and Open as text, tab paint, first view shows all nodes, a
  right-click shows the canvas menu and the card menu, an After chip
  removes a wire and "+" adds one, a click on a prompt opens the card
  dialog, the rules and preview dialogs paint, export writes `NAME.md`,
  the plan has the flow file and a Mermaid flowchart, the cards show the
  newest run with Approve on a gate that waits; with synthetic pointer
  events in a headless frame) and `flow::tests` (draft to TOML and back,
  save rules, flow rules).
  Native GUI, macOS, test-support build with
  `TERMINATOR_FIXTURE_FLOW_EDITOR`: the tab showed the toolbar, the three
  cards and a canvas menu in the app menu style (window screenshot). Not
  verified in a running GUI: clicks, drags of cards and wires, the
  dialogs, Float window, Export and Save from the tab (no reliable
  synthetic input), the modal dialogs, the restyled Flows window, and
  the run state on the cards with a real run.
  Live provider, runner API (no GUI), isolated daemon: Claude Code as a
  step with a fixture hook file (`claude --settings FILE`), a flow with
  `rules`, a gate and a shell step. Claude wrote the file from its prompt
  and the file from the flow rules, the gate waited, `flow approve`
  started the last step, and the run ended with all steps done.
  Known limit: a GUI whose data folder is not the one in the agent's
  installed hooks gets no hook report, so a step fails after 120 seconds
  ("No agent hook report"). A development build beside an installed app
  is such a case.
  `vendor/egui-snarl` and `vendor/egui-scale` are patched to egui 0.37
  (see each `UPSTREAM.md`).
- Not verified: a click on the window's buttons (Approve, Reject, Send,
  Cancel run) and the Run flow… window in a running GUI (unit-tested
  only), and real agents with the installed hooks and the live daemon.
- MCP, real PTY, isolated daemon: JSON-RPC lines on the stdin of
  `terminator-hook mcp` (legacy `initialize`, then `tools/call`).
  `flow_context` gave the run and step, `flow_approve` was an unknown
  tool, `flow_ask` waited and returned the text of `flow answer`, and
  `flow_report` ended the step and the run as done. No MCP client program
  (Claude Code, Codex) was used.
- `cargo xtask integration` (all groups) did not end in three runs of five
  on this machine: the existing `stalled_attachment` regression stayed in
  its socket read (`regressions/daemon.rs:96`, seen in a process sample).
  One of those runs was a trial with the flow group after the other
  groups, and it stopped before the flow group started, so the flow group
  is not the cause. One run without the flow group ended correctly, one
  run failed in the `run` group with a broken pipe while another cargo
  build ran, and `--only regressions` and `--only flows` pass. Not
  checked on `master`.
- Cause and correction of that stop: the daemon sends a heartbeat frame
  every 2 seconds, so the test's 5-second read timeout never fired. On a
  loaded machine the shell made its output late, the test read all of it
  before the daemon's 3-second write deadline, the daemon kept the
  attachment, and the read loop had no end. The test now waits for the
  saved output before the stall, and its read loop has a 30-second limit.
  The same stopped case is in a leftover folder of 2026-11-15, before the
  flow work. After the correction the full set passed three times in
  sequence (load average 28 at the start).
- `panel_buttons_write_only_the_users_answers` covers the tool window's
  Approve, Send and Cancel run actions (the files they write, and that
  they make no terminal).

## Radio playback after a pre-roll (103FM) — 2026-11-18

- Cause: 103FM sometimes starts the stream with a pre-roll MP3 file. Its
  Info header gives a frame count (30 seconds), and gapless trimming in the
  decoder dropped all audio after that count. Of four fetches, two started
  with a pre-roll. Streams now decode with gapless trimming off and report
  no duration.
- `stream_plays_past_the_frame_count_of_a_leading_info_header` builds the
  stream from generated silent MP3 frames; it fails with gapless trimming
  on.
- Output: a buffer underrun no longer stops playback, and other output
  errors can be retried (no test; needs a real device change). Pause and
  underrun silence fill full frames
  (`pause_and_underrun_keep_stereo_channel_order`). A radio stream with no
  audio for 15 seconds reconnects
  (`radio_without_audio_fails_for_a_reconnect`,
  `paused_radio_and_local_files_have_no_stall_deadline`).
- The muted live 103FM check played 35 seconds on the default output device
  on macOS. That connection got no pre-roll, so it is one network/device
  observation, not proof of the pre-roll fix. The muted local-audio check
  passed.
- Not verified by ear: the station was not played in the GUI.

## Float window for Browser tabs — 2026-11-17

- Browser tabs (Excalidraw drawings included) now have Float window. The
  vendored `egui-winit` records each viewport's window handle
  (`viewport_window`), and the browser host makes the native view a child of
  the window that shows the pane. A pane that moves between windows gets a
  new view, so its page loads again. Popup covers are kept per window; a
  center page or dialog hides only main-window views. Views of a closed
  floating window are dropped in the same frame.
- Tests: `floatable_excludes_only_player`,
  `floated_browser_keeps_state_and_follows_navigation`,
  `popup_in_another_window_does_not_hide_the_pane`.
- `cargo clippy --workspace --all-targets --all-features -- -D warnings`,
  `cargo test --workspace --all-features --locked` (GUI 2056 passed, 5
  ignored) and `sh scripts/check.sh sarah` passed.

Not verified: no native run. Not tested: the WKWebView in a real second OS
window, dock-back of a live page, and WebKitGTK on X11. Cmd+F and the zoom
keys read the main window's focused pane; in a floating window use the
toolbar menu.

## Carbon appearance and compact tool bars — 2026-11-10

- Carbon is the default for new appearance configurations and a selectable
  preset. Explicit saved colors, font settings, and keyboard shortcuts remain
  unchanged. Shared styles cover menus, dialogs, popups, fields, and tool tabs.
- Tool bars show pinned and active tools; More keeps all ten tools available
  on either side. Headless input tests open unpinned tools from both menus.
  Preference tests check pin persistence, duplicate pins, and older files.
- macOS app/core library suites: 1,696 app tests and 249 core tests passed;
  five app tests ignored. The sandbox prevented filesystem watches and Git
  hook IPC; the same serial command passed with native OS access.
- After the narrow Settings layout fix, all 35 `settings_` tests passed,
  including new checks that form controls, navigation, and footer stay inside
  the card. Narrow forms stack labels above controls and put section choices
  above the form.
- Workspace binaries and examples built with test support. Workspace Clippy
  with all targets/features and `-D warnings`, formatting for changed crates,
  `git diff --check`, and Sarah size checks passed.
- Native macOS `gui ui-cleanup` passed at normal 1x and narrow 2x sizes.
  `gui popup` passed: close confirmation, all-tools menu, pin selection,
  restart with the pinned tool, and unchanged fixture session PIDs.
  Captures were inspected; the first narrow capture exposed Settings clipping,
  which was fixed and captured again. Native capture required desktop access.
- Screenshots: [tools menu](screenshots/carbon/more-tools.png),
  [close dialog](screenshots/carbon/shell-close-dialog.png),
  [Settings](screenshots/carbon/settings.png), and
  [narrow Settings](screenshots/carbon/settings-narrow.png).

Linux native rendering and live-provider behavior were not tested in this pass.
The test fixtures used disposable data and did not replace the live daemon.

## PDF viewer (hayro) — 2026-12-16

Unit tests only; no GUI fixture or live daemon was run.

- A checked-in two-page fixture parses to 2 pages (200 × 100 and 100 × 300
  points); page 1 renders to 200 × 100 pixels with its blue box in place,
  page 2 at scale 2 to 200 × 600, and a missing page is an error.
- Corrupt bytes give "not a valid PDF"; password and unsupported encryption
  map to their messages; a file over the read limit is refused before
  parsing, and a folder is refused.
- A 1,000,000 × 500,000 point MediaBox lays out at 14,400 points a side and
  renders within 4096 pixels; a scale past the limit is refused.
- Zoom clamp and steps, fit width, render scale cap, page tops and
  page-at-offset, page keys, the LRU order, the 8-texture cap, stale
  generations, cancelled renders of pages that scrolled away, and a failed
  or cancelled load.
- `.pdf` in any case maps to the PDF viewer.
- Layout: a PDF tab persists as `{path, kind: "pdf"}`, bumps the layout to
  v17, round-trips, and v18 is refused.

## Mermaid files and CSV/TSV table viewer — 2026-11-09

Unit tests only; no GUI fixture or live daemon was run.

- Mermaid: `.mmd`/`.mermaid` get the Markdown Edit/Preview/Split predicate;
  a file renders as one fence with a 256 KiB cap (the inline 32 KiB cap still
  applies to Markdown fences); a one-diagram document is detected; the
  generated fence outlasts backtick runs in the source.
- Tables: delimiter detection (TSV tab, CSV `;` only when steadier than `,`,
  quoted commas ignored), header and quoted cells, the 100,000-row cap and
  truncation note flag, sort order (numbers, text, empty) both ways, the
  case-insensitive filter, the header click cycle, extension mapping, and the
  bounded non-blocking read.
- Layout: a `Tab::Document` persists as `{path, kind}`, bumps the layout to
  v13, round-trips, version-2 layouts still load, and v14 is refused.

## Remote app windows (remote-apps-v1) — 2026-11-08

Branch `worktree-remote-apps`. A remote X11 app on an SSH host opens as a
Terminator tab through wprs (docs/REMOTE_APPS.md). Checked on macOS (Apple
Silicon) with Linux parts in an arm64 Debian container; not yet on a real
x86_64 host.

- Bridge, Linux container: 33 unit tests; `dev/bridge-e2e.sh` (reattach,
  first frame 164x164, resize to 400x300, close) and
  `dev/bridge-ensure-e2e.sh` (the bridge starts wprsd with its own cookie,
  a client without the cookie is refused, a second bridge reuses wprsd),
  also with `TERMINATOR_WPRS_WRAPPER`: pass.
- Daemon over SSH, `dev/daemon-e2e.sh` (isolated daemon, Docker sshd host
  from `dev/sshd.Dockerfile`): connect, shared-memory frame, resize, a
  killed bridge reconnects after 1 s with the same window ID, evdev keys
  typed into an xterm reach it (`hi`), clipboard text offered from this
  side is read by `xclip -o` on the host, text copied with `xclip` on the
  host reaches the session state, close, disconnect: pass (two runs).
- GUI, `dev/gui-e2e.sh` (isolated daemon and GUI, seeded layout): xclock
  opened as its own tab and filled it (screenshot checked).
- `cargo clippy --workspace --all-targets --all-features -- -D warnings`,
  `sarah`, and the core (241), daemon (166) and GUI (1487) test suites: pass.
- Verify recipe with a local sshd: SSH terminals still work; connecting a
  host without the bridge reports `wprsd_missing`.
- On the real CentOS 7 host (no root, NFS home, X66 in use): nix-portable
  Xwayland 24.1.14 and `host-smoke.sh` (wprsd + Xwayland + xclock with the
  private cookie) pass.

Not checked yet: mouse clicks and the cursor in a real app, the GUI's
Cmd+C/V mapping in a live window, the static x86_64 bridge on the CentOS 7
host, and wprsd under `nix-portable` outliving the bridge.

### Review fixes — 2026-11-09

Branch `worktree-remote-apps-fixes`: `Ready` after the window replay (the
GUI closes tabs only then), bridge takeover (`bridge.pid`, `taken_over`),
the private directory in `/tmp`, `wprsd.json`, the `host_setup` error,
`PROTOCOL_VERSION` 2, backoff reset only on `Ready`, damage-rectangle
frames end to end (bridge, daemon writes packed rectangles straight into
shared memory, `regions`, GUI texture patches, cached shared-memory
readers), cursor and clipboard sent only when changed, a
stdout writer thread (frames only while it is idle), and GUI input fixes
(pointer leave, key release for a covered tab, one input view per window,
a second close within 5 s closes the tab).

- Bridge, Linux container: 38 unit tests and clippy; `dev/bridge-e2e.sh`;
  `dev/bridge-ensure-e2e.sh` now also holds one bridge, starts a second,
  and sees the first end with `TakenOver` on the same wprsd; with
  `TERMINATOR_WPRS_WRAPPER` too: pass.
- Daemon over SSH, `dev/daemon-e2e.sh`: all earlier steps, plus a host-side
  second bridge ends the session as `failed`/`taken_over`, connecting again
  brings the same window ID back, and an unknown session answers
  "Unknown remote-apps session": pass.
- `crates/sys`: `publish_packed` test (rectangles land in place; a bad
  rectangle writes nothing): pass.
- Separate damage rectangles (`compose::Damage`) and wprsd's
  `ReplayDone`: bridge 40 tests; `bridge-e2e.sh` trace shows
  `wprs: ReplayDone` then `Ready`; ensure, wrapper, daemon and GUI e2e:
  pass.
- Host tools: `build-host.sh` now also builds static x86_64 `wprsd` and
  `xwayland-xdg-shell`; all three are static-pie, and `wprsd --help` runs
  in a `centos:7` container. With `TERMINATOR_WPRS_WRAPPER` giving only
  Xwayland, the bridge starts the wprsd beside it (`bridge-ensure-e2e.sh`
  with the tools copied next to the bridge): pass.
- Root `Cargo.toml` excludes `.claude`: in a scratch copy of the layout
  (outer workspace, nested worktree with excluded vendored crates),
  `cargo fmt --all --check` fails without it and passes with it.
- GUI, `dev/gui-e2e.sh`: the seeded tab of a missing window closed after
  `Ready`; xclock opened as a tab and its hands update through damage
  patches (screenshot checked).
- Workspace clippy (`--all-features`), daemon remote-apps (18) and GUI
  remote-apps (12) tests: pass. sarah: the remote-apps files pass; three
  items fail on master too (`app/types.rs`, `core/ipc/mod.rs`,
  `remote_apps_ui/keys.rs::evdev`).
- `delete_file_in_the_git_panel_still_moves_the_file_to_trash_during_a_commit`
  fails on master too (unrelated).

## Empty pane focus at startup — 2026-11-07

Removing the last dock pane now clears its focus. Loading a saved empty tree
clears stale focus before validation, for legacy and versioned layouts.
Invalid focus in a populated tree and unknown layout versions still fail validation.
Focused workspace tests cover last-pane removal, repair across layout versions
2 through 10, preservation of another tab, and a second save/load cycle.
Passed: `cargo test -p terminator --lib --locked workspace::layout_tests`
(41 tests), `cargo fmt --all --check`, `cargo clippy -p terminator --all-targets -- -D warnings`, and `git diff --check`.
Native startup and the installed GUI have not been checked or restarted.

## JetBrains parity: keys, editor, search, Git, design — 2026-11-05

Source: eight tracks on base `5a452a3` (keys, design, LSP, editor, search,
Git, Commit Log filters, missing folder), merged in one worktree, then the
shared font and radius scale and a review of six areas. macOS (Apple
Silicon) only.

Final checks on the merged tree:

- `cargo fmt --all --check`: pass.
- `cargo clippy --workspace --all-targets -- -D warnings`, with and without
  `--all-features`: pass.
- `cargo nextest run --workspace --all-features --locked --profile ci`:
  2465 passed, 5 skipped.
- `sarah --fail-on-warn`: only the old allowed warning
  (`crates/daemon/src/remote/terminal.rs` `prepare`, 85 lines).
- `cargo xtask async-boundary`: pass.

Review: six reviewers found 30 bugs in the merged change. All 30 are fixed,
each with a regression test that failed before the fix. The last one was:
Stage, Unstage or Shelve while a commit hook runs can change what the commit
contains. One guard now refuses those actions in that repository while the
commit runs (the branch switch also while it pushes). Three more reviewers
(coverage, correctness, tests) checked the guard and found 15 items, 3 of
them medium: a stage sent just before Commit could land during the hook,
Unix-only test code broke the Windows clippy run, and two reviewers found
the same race. All are fixed with tests, and this entry records the last one.

Evidence by kind:

- Unit and egui frame tests with isolated temporary state: key routing and
  migration, tool window focus and Esc, Find and Replace in Files, editor
  state, completion and snippets, and a source guard that rejects literal
  font sizes and corner radii.
- Real Git repositories in temporary folders: a commit with a slow
  post-commit hook (Cancel after the commit landed), Compare with a renamed
  file, and Commit Log filters. With a pre-commit hook that waits, a Stage
  asked for during the hook stays out of the commit, and a hunk staged just
  before Commit is in the commit and seen by the hook.
- `/verify` recipe (isolated daemon, local `sshd` on 127.0.0.1:2299): an SSH
  terminal and a Mosh terminal each ran a command and showed its output.
- Real child processes: Cancel sends SIGINT first (a shell INT trap runs),
  and long user commands keep the end of a large output.
- Live provider (rust-analyzer on PATH; the tests skip without it):
  diagnostics and hover, completion, completion resolve with docs and import
  edits, and a new check after `didSave`. The `didSave` fixture now has a
  `Cargo.lock`. Without it, the first `cargo check` wrote one, rust-analyzer
  reloaded the workspace, and the check that the save asked for was
  sometimes lost (12–33 s, and failures under load). Alone, it now takes
  about 5 s. In one full run under load, rust-analyzer still dropped the
  check after the save, so the test saves again every 20 s (maximum
  2 minutes), as a user does.

Not verified:

- Native GUI fixtures (`cargo xtask gui …`), the packaged app and
  screenshots. Three changed xtask fixtures and the landing capture compile
  but did not run.
- Linux and Windows. The Linux key rules have unit tests only. The Windows
  clippy cross-check (`scripts/check.sh windows-clippy`) still stops on one
  unused import in `native_editor/disk_tests.rs` that is also on `master`.
- A live older daemon. No daemon code changed and the change adds no daemon
  request; the new default keys are string entries in the saved keymap.

## Release build time (#67, #69, #71) — 2026-11-02

Source: Cargo timing reports from release runs 41310177079 (0.141.0) and
41352468095 (0.143.0), plus a local profile comparison.

| Package build (`xtask package`) | macOS arm64 | Linux x64 | Linux arm64 | Windows x64 |
| --- | ---: | ---: | ---: | ---: |
| 0.141.0, total | 502 s | 397 s | 279 s | 727 s |
| 0.143.0, total | 305 s | 428 s | 285 s | 1255 s |
| 0.143.0, dirty units | 32 of 741 | 31 of 948 | 31 of 944 | 752 of 767 |
| 0.143.0, `terminator` bin unit | 186 s | 286 s | 191 s | 496 s |

- Every release bumps the workspace version, so all about 30 workspace units
  rebuild in every release. `cache-workspace-crates` cannot reuse them; it
  only adds cache size.
- The bin units (`terminator`, `terminator-daemon`, `terminator-hook`) hold
  thin LTO and the final link. They are 75–85% of the warm package build.
- Windows 0.143.0 restored a 1.1 GB cache from a restore key, but 752 of 767
  units were dirty (a full rebuild, 21 min). The repository Actions cache was
  9.98 GB of its 10 GB limit, so release caches are evicted often. The cause
  of the Windows miss is not proven.

Local warm rebuild after a workspace change (Apple Silicon, macOS, release
binaries for the package, two rounds; the first full builds were disturbed by
other load and are not used):

| Profile | Rebuild | `terminator` | daemon | hook |
| --- | ---: | ---: | ---: | ---: |
| thin LTO, 8 CGU (current) | 93 s, 83 s | 81.6 MB | 14.1 MB | 7.95 MB |
| no LTO, 16 CGU | 19 s, 15 s | 82.0 MB | 15.0 MB | 8.13 MB |
| thin LTO, 16 CGU | 88 s, 86 s | 83.1 MB | 14.3 MB | 8.17 MB |

Decision: LTO, not codegen units, is the cost. The release profile is now
`lto = false`, `codegen-units = 16`: the warm release rebuild is about 5×
faster for +0.5% to +7% binary size. Runtime performance without LTO was not
measured; the GUI work is mostly drawing, PTY and I/O, so the expected loss
is small. `cache-workspace-crates` is now `false` for
release builds: it gave no reuse and only added cache size.

## Syntax-aware diff (#77) — 2026-11-02

No-go for now. See `docs/SYNTAX-DIFF-EVALUATION.md`.

## Shared action rules, alert review, type-ahead (#78, #79, #83) — 2026-11-02

#78: `App::shortcut_applies` and `App::session_action_applies` are the one
availability rule for shortcuts, the palette and the terminal context menu.
Pinned palette actions now use it (Move terminal to main/lower pane were
listed when they did nothing). `SESSION_ACTIONS` moved out of the palette, so
shortcuts follow it too. Copy working directory copies the remote project
root for SSH sessions from every entry point. `Action::icon()` gives each
action one Lucide icon; menus, the header and the split menu reuse
`Action::label()`/`icon()` where the meaning is the same. Pane menus keep
local strip/window checks because the docks are checked out while they
paint. Check for Updates in the palette opens the Updates page, so it was
not gated. Action IDs and keybindings did not change.

#79: alert to first diff was 4–6 actions. Now:

| Path | Before | After |
| --- | ---: | ---: |
| OS notification click to agent terminal | 2 (click, modal Go) | 1 |
| Agents card to changed files | 2–3 (Go, Git tool, maybe sidebar) | 1 (Review changes) |
| Alert to first diff | 4–6 | 2–3 |

The notice card stays for an agent whose session has ended. Review changes
is read-only. Not changed (recorded): Search Everywhere previews (cost more
than the benefit now); keyboard navigation in the Git file list and commit
log (follow-up; diff tabs already have F7/Alt+F7); `context_session` keeps
its live-session rule because agent worktrees are their own projects.

#83: type-ahead in `vendor/egui_term/src/backend/typeahead.rs` with 8 unit
tests from the JediTerm behavior. Settings → Terminal & Editor →
Type-ahead (Auto, On, Off), stored in `ui-preferences.json`; editors are
always Off. Not run: a manual SSH session with added delay, and native GUI
fixtures.

macOS: `cargo fmt`, `cargo clippy --workspace --all-targets --all-features
-D warnings`, `cargo test --workspace --all-features --locked` and
`sh scripts/check.sh sarah` passed. `cargo xtask gui` fixtures were not run.

## Shell integration, Local History, gutter staging, link filters (#81, #82, #84, #87) — 2026-11-02

macOS: `sh scripts/check.sh all` (async-boundary, fmt, build, clippy, audit,
deny) and `sarah` passed. `sh scripts/check.sh test`: 1787 tests; two new
link-filter tests failed on the first run (a wrong expectation and the
quote/punctuation trim order), were fixed, and then passed. The zsh and bash
integration snippets are run by unit tests in real shells. `cargo xtask
integration`: the first run timed out once in the blocked-paste Stop case
(session still `stopping` after 5 s); the second run passed. No native GUI
fixture was run for the Commands page, the Local History page or the gutter
Stage hunk / Show diff buttons. Gutter staging has no test against a real
Git repository. CI caching (#68, #69) and release timing (#71) need two
release runs to measure.

## Event-driven GUI fixtures (#144) — 2026-11-02

Converted: diff-hunks, legacy-diff, reviews, terminal-actions, browser. A
`wait` action fires when its target holds still for 3 frames and its
conditions pass (`present`, `absent`, `file`, `settle_ms`). Waiting actions
do not fire in the first 1.2 s (startup panels redraw rows, and a click
before then was lost). `retry_previous_ms` fires the previous step again (at
most 3 times per case) when a popup target does not show, because egui can
drop a right-click. Vim key steps keep a 150 ms gap: no state shows that a
key was handled.

macOS, `cargo xtask gui all --jobs 8`: 23 of 23 passed. In the parallel pass,
diff-hunks (case timeout under load) and scrolling-bounded (not converted)
failed, then passed alone. Before this change, the issue recorded 8 of 23
parallel failures. Each converted case also passed alone.

## Linux release checks in CI (#145) — 2026-11-02

`cargo xtask release` no longer runs the Linux Docker stage by default
(`--with-linux` restores it) and does not wait for CI. CI job
`linux-release-check` builds the same `scripts/release-linux.Dockerfile`
image and runs `scripts/release-check.sh`. Unit tests passed. The CI job has
not run yet; the next release run is its first check.

## Terminal resize and replay tests (#74) — 2026-11-02

Status: passed on macOS 2026-11-02 (`cargo test --workspace --all-features`: 1738 passed, 0 failed; `cargo xtask integration`: passed, `resize_replay` true). Linux runs in CI.

Parser and replay (`crates/daemon/src/terminal_events/resize_tests.rs`):
`main_screen_shrink_and_expand_cycles_replay_the_daemon_screen`,
`alternate_screen_resize_while_detached_replays_and_restores_primary`, and
`live_output_after_a_detached_resize_matches_a_continuous_parser` compare the
vt100 screen with its attachment replay in an Alacritty `Term` (history,
visible rows, cursor, size) after each width/height shrink and expand.
GUI model: `gui_height_resize_keeps_the_selected_text_and_width_resize_clears_it`
and `gui_width_reflow_round_trip_restores_wrapped_text_and_cursor`.
Real PTY (`cargo xtask integration`, `integration/resize.rs`): live `Resize`,
resize while detached, and alternate-screen replay at a new size; the shell
reports each size with `stty size`. Native rendering evidence: not collected.
Known gap, not changed: vt100 does not reflow on width change, so the daemon
replay can differ from a GUI that stayed attached and reflowed.

## Reconnect and snapshot replay fault tests (#75) — 2026-11-02

Status: passed on macOS 2026-11-02 (`cargo test --workspace --all-features`: 1738 passed, 0 failed; `cargo xtask integration`: passed, `resize_replay` true). Linux runs in CI.

Transport faults (`crates/core/src/async_client/fault_tests.rs`), isolated
sockets and catalogs only: `silent_open_connection_fails_a_read_at_its_deadline`,
`silent_open_connection_after_a_mutation_is_uncertain_and_sent_once`,
`concurrent_requests_receive_only_their_own_delayed_replies`,
`delayed_old_snapshot_is_observed_after_the_newer_one`, and
`owner_change_during_snapshot_assembly_supersedes_instead_of_mixing`.
GUI apply rules (`app/tests/daemon_recovery.rs`):
`delayed_reply_from_an_old_connection_cannot_replace_a_newer_revision` (also
checks that the next update is applied once) and
`delayed_reply_from_a_previous_owner_cannot_replace_the_new_catalog`. Live
output after an attach snapshot is covered by
`live_output_after_a_detached_resize_matches_a_continuous_parser` (#74).
Observation, not changed: a PTY read that ends inside an escape sequence at
the moment of an attach would send the rest of that sequence after a clean
snapshot; the GUI could show those bytes as text. No test covers it yet.

## Filesystem watcher recovery (#76) — 2026-11-02

Status: passed on macOS 2026-11-02 (`cargo test --workspace --all-features`: 1738 passed, 0 failed; `cargo xtask integration`: passed, `resize_replay` true). Linux runs in CI.

Tests (`crates/app/src/daemon_link/refresh/recovery_tests.rs`):
`event_burst_stays_bounded_and_wakes_the_worker_once`,
`rescan_flag_and_watch_errors_relist_every_visible_folder`,
`symlink_seen_dangling_mid_retarget_relists_its_folder`,
`recreated_root_is_watched_again_under_the_same_path`,
`failed_watch_keeps_polling_until_the_path_returns`,
`deleted_and_recreated_root_refreshes_and_keeps_watching`,
`symlinked_folder_follows_retarget_removal_and_recreation`, and
`overflow_with_a_slow_consumer_refreshes_tree_and_git_once`.

Fixes in `refresh/live.rs` and `refresh/mod.rs`:
- `rewatch` compared only target paths. inotify drops the watch of a deleted
  directory, so a recreated root or folder with the same path was not watched
  again (only the 30 s poll saw changes). It now also compares device/inode.
- A failed watch reported polling only on the first pass; later passes used
  the 30 s interval. The failure now stays until the targets change.
- A symlink event recorded while the link was dangling did not re-list the
  link folder. A changed path now also matches the visible path itself.

notify vs JetBrains fswatcher: both use FSEvents on macOS and inotify on
Linux. fswatcher (Apache-2.0, first published 2026-09, few users) gives
async per-path streams, explicit `Rescan` events, symlink canonicalization,
and watches for paths that do not exist yet; it needs Tokio `full` and
`futures`. notify 8.2 (CC0-1.0) is mature and widely used, already in the
tree, and gives synchronous callbacks and `need_rescan()`. Terminator already
canonicalizes, coalesces into a bounded latest-value set, rescans on overflow,
and polls on failure. Decision: keep notify. No measured gap supports a
replacement; revisit if the recovery tests show backend faults that the
identity check and polling cannot cover.

## Windows Git history path assertion — 2026-10-29

Actions run `40931234238`, job `123650002272`, passed 1,557 tests and failed
only `history_files_and_revision_diffs_follow_commits`. Git returned ordinary
Windows paths while the assertion expected Rust's canonical verbatim prefix
(`\\?\`). Both name the same existing fixture files. The assertion now
canonicalizes the returned fixture paths before comparison. Production path
handling is unchanged.

Validation: all seven Git history tests passed on macOS. Strict Windows-target
Clippy passed for all workspace targets and features with the Zig wrapper.
Formatting and diff whitespace checks passed. No push or hosted rerun was made.

## Windows release checks — 2026-10-29

Actions run `40924198229`, job `123625314257` (`checks / Checks
(windows-2025)`), failed five of 1,557 tests at commit `0613e3a2940a`.
The ignore-list test expected forward slashes from native Windows display
paths; it now compares `PathBuf` values. Two Git history tests failed because
canonical file parents had a Windows verbatim prefix while the Git root did
not. Diff path resolution now canonicalizes the root before comparison, with
a regression for native and canonical roots and existing and deleted files.

The two SSH failures assumed Unix control sockets on Windows, where OpenSSH
multiplexing is disabled. The socket length test is now Unix-only; a Windows
test checks that no control socket is returned. The daemon's shared-control
reference test uses an injected resolver on every platform.

Validation: 34 focused macOS tests passed, including Git history, snapshot
path boundaries, ignore lists, SSH arguments, and shared-control references.
Strict Windows-target Clippy passed for all workspace targets and features
using the repository's Zig toolchain wrapper. Formatting and diff whitespace
checks passed. No push or hosted rerun was made; Windows runtime behavior
still requires a fresh Actions run.

## Linux release coverage linker — 2026-10-29

`run-ImqlqK/linux/run.log` failed before tests ran: GNU ld was killed with
signal 9 while linking the instrumented GUI binary test harness. The local
Docker VM reports 18 CPUs and about 8 GB of memory. Parallel large links can
exceed that memory limit. Linux release coverage now passes `--build-jobs 1` to
serialize compilation and linking. Test execution keeps its existing parallelism
and the 50 percent line coverage requirement.

The first coverage rerun linked successfully and exposed a shortcut routing
failure. Linux maps stored `command+F` to Ctrl+Shift+F, the editor's Find in
Files chord. The app now recognizes editor navigation chords before consuming
global shortcuts. The existing chord regression checks Find in Files too.

Validation: the same cached Linux ARM64 release image completed coverage with
1,534 tests passed, six skipped, and 59.03 percent line coverage (50 required).
Source was mounted read-only, with writable Cargo and test-report volumes.
The release command regression and all 11 macOS shortcut tests passed.
Strict Clippy passed for all targets and features of `terminator` and `xtask`;
formatting and diff whitespace checks passed. The full release, native GUI
fixtures, and packaging were not rerun. Coverage output is retained locally at
`.artifacts/verification/linux-coverage-fix/run.log`.

## Release Rust diagnostics fixture — 2026-10-29

The host log for `run-RZShxQ` reports 1,604 passing tests and one timeout:
`lsp_manager::tests::live_rust_analyzer_diagnostics`. The release uses
`cargo run` with a shared `CARGO_TARGET_DIR`. Test language servers inherited
that directory, so their `cargo check` could wait for the release parent's
build lock. Other Rust server tests can answer from analysis without that check.

The direct server path, used only by tests, now removes `CARGO_TARGET_DIR`.
Each temporary project uses its own build directory. The GUI service path
keeps its environment. The diagnostic timeout now includes the server note.

Validation: an isolated Cargo check with the shared directory locked reported
`Blocking waiting for file lock on artifact directory`. With that lock still
held, all 29 LSP manager tests passed in 2.47 seconds, including real Rust
diagnostics, hover, completion, formatting, and other Rust server requests.
The TypeScript test skipped its live checks because TypeScript was unavailable.
Formatting and diff whitespace checks passed. The full release was not rerun.

## OSV block-buffer finding and release gate — 2026-10-27

Actions run `40454143596` failed only OSV-Scanner, on
`GHSA-qwgh-2vcv-g2f7` for `block-buffer 0.10.4`. The advisory describes
corruption of an inline cursor after a caught callback panic. Source review
shows that 0.10.4 stores its cursor in a separate field; an isolated Rust
program ran the advisory input and callback panic, checked that the cursor
stayed at 2, then reused the buffer successfully. This is a local assessment
of a false positive, not an upstream correction of the advisory range.

Added an OSV exception for this advisory. Before cargo-audit runs, a workflow
check inspects Cargo lockfiles, including vendor lockfiles. It permits 0.10.4
or stable versions at least 0.12.1. Checks with temporary lockfiles accepted
0.10.4, 0.12.1, and 0.13.0; they rejected 0.11.0, 0.12.0, and 0.12.1-rc.1.
Other advisories remain enabled for 0.10.4.

The release upload now requires the security workflow to pass. The recorded
run published despite the OSV failure because that dependency was absent.

Validation: official OSV-Scanner 2.6.0, with its downloaded checksum verified,
completed the workflow's recursive scan and reported `No issues found`.
Actionlint passed on temporary copies with existing `parallel` groups expanded
into sequential steps; the installed actionlint does not support those groups.
Diff whitespace checks passed. No commit, push, hosted rerun, or release change
was made.

## Windows SSH and SFTP checks — 2026-10-26

Actions run `40303301309` failed two daemon tests on Windows. The SSH command
test now accepts the platform executable name (`ssh.exe` on Windows), without
case sensitivity. SFTP remote path validation uses POSIX separators on every
client OS. Local paths still use the client OS rules. The transfer fixture uses
the system temporary directory and checks relative local paths, remote Windows
paths, parent traversal, controls, and unsafe transfer IDs.

Validation: all 65 daemon tests passed on macOS. Strict Windows-target Clippy
passed for all daemon targets and features with the Zig C toolchain. Formatting
and diff whitespace checks passed. Hosted Windows execution and live SFTP
transfers have not been repeated.

## Linux release SSH client — 2026-10-26

The release log in `.artifacts/releases/run-y0TzOF/linux/run.log` failed the
SSH terminal command test because the release image had no OpenSSH client.
Added `openssh-client` to `scripts/release-linux.Dockerfile`.

Validation: the complete Docker image built for Linux ARM64. Both `ssh` and
`sftp` are available. The exact failing test passed in that image, using the
cached coverage test executable from the release run. No SSH connection was
made. The full release pipeline, packaging, and Linux x64 were not rerun.

## Perforce source control — 2026-10-26

The Git / Perforce sidebar detects configured Perforce folders when Git is
absent. Status uses `fstat -Ro` and `reconcile -n -l`; refresh is read-only.
The native viewer compares the synced have revision with the workspace and
disables editing and Git hunk actions. File actions run through the bounded
async process service. Perforce children share a serialization key. Canonical
filesystem paths and Perforce client-root paths remain separate for macOS aliases.

Validation:

- App library suite: 687 passed, 5 ignored. The initial sandbox run could not
  bind fixture sockets; the successful run had local socket access.
- Perforce parser and headless panel tests passed, including the submit
  confirmation interaction. A separate rendering check covers read-only diffs.
- `scripts/test-perforce.sh` passed with official P4/P4D 2026.1 binaries and a
  temporary server over stdin/stdout. It covers detection, opened and offline
  changes, added/deleted files, spaces and revision characters in file names,
  path aliases, native snapshot content, reconcile, edit, shelve, unshelve,
  submit, sync, invalid changelist arguments, and outside-folder rejection.
- Strict app-library Clippy passed. Test builds report existing unused imports
  in navigation test modules.

No user Perforce server, login, or workspace was used. No running GUI or daemon
was replaced. Native desktop appearance, remote server connectivity, SSL/SSO,
stream switching, resolve, and production workspace behavior remain unverified.
Revert, resolve, changelist creation, stream changes, and shelf deletion use the
terminal. Numbered changelist submission includes the entire changelist.

### PR 51 merge and review — 2026-10-26

Merged the current master into the Perforce branch. Resolution preserves SSH
project isolation, remote diff labels and read-only behavior, both GUI modules,
and both sets of validation notes.

Review fixes reject failed raw Perforce reads, including errors reported on
stderr with exit code zero. JSON failures without a structured error cannot
be treated as successful empty queries. Only warning-level EV_EMPTY records
are allowed for empty queries. Diffs verify the client mapping before treating
an absent fstat record as a new file. Filesystem path resolution runs on the
filesystem pool. Read-only diffs reject saves and hunk actions in the worker,
as well as disabling GUI editing. The narrow sidebar shows Git or P4 and keeps
its action identity stable; the full label is available on hover.

Validation: 1,282 workspace tests passed, with five ignored. The separate
isolated P4/P4D fixture passed, including failed raw print, excluded mapping,
and unrelated-directory regressions. It used disposable server/account/client
state and no user credentials. The existing headless GUI interaction checks
passed. Strict workspace Clippy, formatting and diff whitespace checks passed.
Native desktop appearance and a user Perforce server were not tested in this
review. No installed GUI or live daemon was replaced.

## SSH remote projects — 2026-10-26

Validation used an isolated macOS client and the Linux Docker fixture in
`fixtures/ssh-project`. The workspace build, formatting, strict Clippy, and
real-PTY integration checks passed. Workspace tests passed: 1,276 tests, with
four ignored. The installed app and live user sessions were not changed.

Twenty-six fixture checks passed. They cover separate remote-project storage,
strict host-key checks, SFTP listing and exact file bytes, Unicode and spaced
paths, root traversal and symlink rejection, bounded preview reads, Git status
and staged/working diffs, and Git paths for subdirectory projects. Independent
SSH terminals started in the remote root without local Terminator tokens.
Neovim ran on the host; dirty-state checks, save, compare and close passed.
A missing remote root did not start a local shell.

Closing and reopening the isolated GUI preserved the same SSH process IDs and
terminal input/output. Stopping the fixture ended SSH sessions and caused
remote reads to fail. Restarting the server did not restart historical shells.
The Docker fixture was then left running for manual use.

The app's native renderer captured the remote Explorer, SSH terminal, Markdown
preview and native diff. The captures were inspected. Preview and diff views
are read-only. Native accessibility inspection was blocked despite reported
permission, so physical dialog interaction was not verified. Renderer captures
and runtime logs are in `/tmp/terminator-ssh-project-runtime/`; these temporary
artifacts are not part of the repository.

Remote previews are limited to 2 MiB. Markdown file links and local images are
disabled in remote snapshots. Remote Git mutations, agent hook forwarding,
native language services and automatic shell reconnection are not provided.
Linux and Windows clients were not tested. See `REMOTE_PROJECTS.md` for use
and fixture commands.

## Modular VNC enhancements — 2026-10-26

The VNC code is split into shared policy models, daemon connection/transport,
credentials, reconnect, input, quality and SFTP modules, and GUI frame/state,
profiles/settings, keyboard/clipboard, display and transfer modules. The
MIT/Apache-licensed vnc-rs fork adds certificate-validated VeNCrypt using
rustls. See `docs/VNC.md` and `vendor/vnc-rs/UPSTREAM.md` for behavior and limits.

Final workspace tests passed: 1,271 tests, 4 ignored. The vendored VNC protocol
suite passed 42 tests, including strict authentication selection and TLS
no-fallback behavior. Strict workspace Clippy, root/vendor formatting, and
whitespace checks passed. Workspace binaries and examples built with test
support; the debug GUI linker reported its large unwind-table warning.
The final dependency advisory check passed with warnings denied: 1,352
advisories checked against 919 dependencies. The unmaintained PEM helper was
removed in favor of the rustls PKI parser; a fresh daemon verified a real TLS
connection and rejected a wrong certificate name after that replacement.
The complete real-PTY integration task exited successfully, including hook
delivery, recovery, repeated shutdown, attachment cancellation and snapshots.

A bounded Docker fixture exposed only localhost ports: plain VNC 15911,
certificate-validated VNC 15912, and SSH/SFTP 15922. Tests used a disposable CA,
keys, known-hosts file, desktop and files. Successful real-server checks cover:

- Plain and TLS authenticated framebuffer delivery; wrong certificate names,
  plaintext TLS fallback and unknown SSH host keys were rejected.
- Server-confirmed resize, monitor metadata, remote cursor data, clipboard
  direction enforcement, bounded input, and Unicode typed text.
- SFTP upload/download byte equality (294,912 bytes), with both upload and
  download refusing to overwrite existing destinations.
- Network interruption, retry, reconnect to the same session, and explicit
  cancellation of retry through disconnect.
- OS keychain save/read/delete, absence of the unique dummy password from
  snapshots and SQLite, and refusal to use it at another endpoint.
- Legacy plaintext-profile migration through actual GUI/daemon activation,
  an active catalog with cleared password fields, and authentication using
  the migrated credential. Dummy keychain entries were removed afterwards.

Runtime validation found and corrected Unicode key-map reuse, SFTP shutdown
waiting on a retained filesystem handle, and premature shared-catalog writes
by prepared daemon generations. Candidate failure preserved the previous
service. Existing archived stores were not erased.

Native GUI checks verified TLS configuration and connection, saved quality/
retry/cursor/resize settings, server resize to the pane, dedicated fullscreen,
and restore to normal workspace chrome. Multiple-monitor pointer mapping and
hidden-tab shortcut capture have focused rendering regressions. Multi-monitor
hardware, physical OS-reserved keyboard capture, native file-picker input and
Linux Secret Service/Windows Credential Manager runtime behavior were not
established by these macOS checks. The Keys menu sends remote system chords
without claiming OS-wide keyboard interception.

Logs: `/tmp/terminator-vnc-enhancements-tests.log`,
`/tmp/terminator-vnc-library-tests.log`,
`/tmp/terminator-vnc-enhancements-clippy.log`,
`/tmp/terminator-vnc-enhancements-build.log`, and
`/tmp/terminator-vnc-enhancements-integration.log`, and
`/tmp/terminator-vnc-enhancements-audit.log`.
Runtime logs and snapshots are under `/tmp/tvnc-feature-fixtures/`:
`runtime.log`, `recovery.log`, `keychain.log`, `migration.log`,
`gui-fullscreen-entry.json`, `gui-final.json`, `gui-final.png`, and
`parser-final.log`.


## VNC clipboard insertion and IDE Search resize checks — 2026-10-25

The first local VNC run established clipboard transport but did not test
insertion into a remote application. Further review found that GUI Paste
only sent ClientCutText, GUI Copy/Cut were ignored, and repeated frame data
could keep replacing the local clipboard. The GUI now sends the configured
remote clipboard shortcuts and applies remote clipboard text only when it
changes. Empty clipboard updates are supported. The Clipboard toolbar menu
selects Shift+Insert, Ctrl+V, Ctrl+Shift+V, or Command+V; the choice persists.

A focused egui rendering test supplies real GUI Paste and Copy events,
including local Command modifiers, through `vnc_screen`. The resulting
VncInput events were delivered to the local TigerVNC session. The test Entry
contained `gui-vnc-paste-ok` after Paste. Copy placed the remote selection
back on the remote clipboard and returned it through VncFrame. A separate
live macOS check received a remote clipboard update, copied newer local text,
then caused further remote frame updates; the local text remained unchanged.
The previous macOS clipboard text was restored after that check.

Search now owns a fixed, clipped footer in each tool stripe. Tools have a
separate clipped scroll area with a zero minimum viewport height. Rendering
regressions cover repeated shrink/grow steps from 650 down to 70 points.
The rebuilt native GUI was also resized through the bottom panel's
accessibility resize handle at fractions 0.3, 0.6, 0.8, and 0.4. Both Search
controls stayed available; native screenshots confirm no overlap at 80%,
and clicking Search opened the Search view. The resize handle uses the same
panel size constraints as a pointer drag. Physical pointer dragging was not
established because desktop input focus remained unavailable to Orca.

Native GUI restart checks show a green GitBranch terminal title and a purple
Database terminal title in the IDE strip, with aligned icons and labels.
Style persistence also has regression coverage. These visual checks used
isolated preferences and sessions, not the installed app's data.

Final validation: `cargo test --workspace --all-features --locked` passed
1,262 tests (4 ignored). Strict full-workspace Clippy, rustfmt, and whitespace
checks passed. The workspace binary/example build with test support passed;
the debug GUI linker reported its existing large unwind-table warning.
The earlier all-in-one workspace-tabs capture fixture still timed out; direct
native screenshots and accessibility actions established the focused GUI
results above instead.

Logs: `/tmp/terminator-all-fixes-workspace-tests.log`,
`/tmp/terminator-all-fixes-clippy.log`, `/tmp/terminator-all-fixes-build.log`,
`/tmp/terminator-vnc-gui-events.log`, and
`/tmp/terminator-local-vnc/clipboard-insertion.log`.
Screenshots: `/tmp/terminator-local-vnc/terminal-styles.png` and
`/tmp/terminator-local-vnc/ide-search-terminal-80-percent.png`.

## Local TigerVNC runtime check — 2026-10-25

An isolated Ubuntu 24.04 Docker container, `terminator-vnc-fixture`, runs
TigerVNC and a Tk test screen at 800 by 600 pixels. The published port is bound
only to `127.0.0.1:15901`. It does not share the host desktop or repository.
The container remains running for manual review; stop it with
`docker stop terminator-vnc-fixture` when finished.

The rebuilt macOS GUI connected through the VNC sidebar's Save & Connect
form, displayed the test desktop, and reported Connected at 800 by 600.
Password saving was off. The saved profile's password remained empty while
the authenticated connection succeeded. Native accessibility writes and
screenshots verified the form and rendered remote screen.

Eleven runtime checks passed against the real TigerVNC server: authenticated
RGBA framebuffer delivery (1,920,000 decoded bytes), an unsaved session
password, server-observed mouse clicks, server-observed typed text,
framebuffer revisions after input, clipboard transfer in both directions,
a wrong-password authentication error, view-only suppression of mouse/key/
clipboard output, disconnect cleanup, and reconnect with a fresh framebuffer.
Input checks used the daemon's VncInput API; the container's event log and
entry/clipboard values established their effects. Desktop coordinate input
through Orca was blocked because macOS reported no focused window, so these
checks do not establish physical GUI keyboard/mouse delivery.

Artifacts are in `/tmp/terminator-local-vnc/`: `results.json`, `exercise.log`,
the server screen script, and native GUI snapshot metadata. The client uses
only `/tmp/terminator-ui-vnc-check`; the installed app and its live sessions
were not replaced. The user's remote VNC server was not used for this test.

## Terminal titles, system clipboard, and VNC forms — 2026-10-25

The app now enables eframe's system clipboard feature. A standalone check
linked to the rebuilt egui-winit library copied text inside the library,
replaced it through macOS `pbcopy`, and confirmed that the next read returned
the external text. The check restored the previous clipboard text. This
covers the stale internal clipboard path used by terminal and VNC form paste.

Terminal context menus now save a session title color and icon in
`ui-preferences.json`. Workspace tabs reserve the extra agent-brand width;
pane titles use the selected color. A focused rendering regression passed at
220, 400, and 650-point heights. Tool stripes scroll above a fixed Search
button, and stripe labels stay clipped inside their button. VNC forms wrap
controls, reject invalid port values, and keep the session password separate
from a saved profile when password saving is off.

The workspace binaries/examples build passed with test support. All 760 app
unit tests passed (4 ignored), including session-only VNC passwords, invalid
ports, and terminal style persistence. Strict app Clippy and formatting passed.
The narrow native `workspace-tabs` fixture timed out during capture in quiet
Glow, visible Glow, and visible Metal runs. These runs do not establish native
title rendering success. The live VNC form was inspected through native
accessibility and a screenshot; its host, port, username, and option controls
were usable. The focused stripe rendering test passed separately.

The supplied VNC endpoint returned an RFB 3.8 banner and authentication types
19 and 2. Authentication and framebuffer display still require password entry
in the isolated rebuilt GUI. No remote keyboard or pointer input was sent.
Test state is isolated under `/tmp/terminator-ui-vnc-check`; the installed app
and its live daemon were not replaced.

Logs: `/tmp/terminator-ui-fixes-build-network.log`,
`/tmp/terminator-ui-fixes-tests.log`, `/tmp/terminator-ui-fixes-clippy.log`, and
`/tmp/terminator-ui-fixes-gui.log`.

## Release run-2nhmMy audit and Linux hook repair — 2026-10-22

The archived host log stopped at cargo audit: RUSTSEC-2026-0382 affected
rustls-webpki 0.103.15, and RUSTSEC-2026-0383 affected webpki-root-certs 1.0.9.
The lockfile now selects the patched versions 0.103.16 and 1.0.10 with their
registry checksums. Dependency changes are limited to those two packages.
The audit gate passed against the refreshed 1,348-advisory database.

The same run's Linux log also failed Cursor sessionEnd duplicate suppression:
four notifications were recorded where three were expected. On that image,
/bin/sh resolves to dash. Hook ancestry did not skip dash, so temporary command
shells supplied different invocation identities. The helper now skips dash as
it already skips sh/bash/zsh/fish, preserving the agent's identity and duplicate
suppression.

Validation: host and Windows strict workspace Clippy passed. The cached Linux
ARM64 release image built the hook, daemon and xtask from an isolated snapshot
of the current working source; hook Clippy and the complete real-PTY integration
suite passed, including Cursor completion/error delivery and duplicate
suppression. Formatting and whitespace checks passed. Logs are
`/tmp/terminator-release-tls-audit.log`,
`/tmp/terminator-release-repair-host-clippy.log`,
`/tmp/terminator-release-repair-windows-clippy.log`, and
`/tmp/terminator-release-tls-linux.log`.

The archived release source/logs were not edited. These are focused validation
results; the complete release pipeline, packaging and publishing were not rerun.


## Real Cursor completion callback repair — 2026-10-22

After the user renewed Cursor login, CLI 2026.10.19-6bbf2c4 returned OK from the
approved isolated ask/print prompt (exit 0). It emitted sessionStart and
sessionEnd, but no stop hook. The actual sessionEnd had reason completed and
final_status completed. The old adapter mapped it to Stopped, so the original
live test produced no completion notification.

The Cursor adapter now uses the sessionEnd reason: completed produces Completed,
error produces Failed, aborted remains Unknown, and user/window close remains
Stopped. Other providers retain their existing session-end behavior. The
sanitized real payload is checked in as
`crates/integrations/tests/fixtures/cursor-session-end-completed.json`.

Validation: all 15 integration-library tests passed; real-PTY integration passed
with sessionEnd-only completion/error checks and duplicate suppression; strict
Clippy passed for integrations, hook and xtask. Replaying the captured real
callback through a Node fixture and the fixed helper created exactly one
Completed inbox notice linked to the process. Repeating it did not add another
notice. No additional provider prompt was sent after this repair. Notification
Center delivery/removal is separate evidence from the earlier direct module
check; notification clicks remain untested. The original live-test report is
`/private/tmp/term-cursor-live-ij_d1b84/report.json`; its missing-notification
result records the defect before the repair, not a passing post-fix run.

Cursor's user hooks were repaired to use a hash-verified copy of the fixed
helper under the application's `integration-helpers/<sha256>/` directory. The
installer preserved a backup of the prior hooks file and unrelated entries.
The exact configured helper passed another captured-callback replay with one
Completed notice and no duplicate. The installed GUI bundle and live terminal
sessions were not replaced or restarted.


## Cursor live verification and current Ctrl+C check — 2026-10-22

The current test-support GUI passed the real-PTY Ctrl+C fixture again: terminal
input followed an editor-to-terminal click, two interrupts reached the shell
(one with selected text), editor-only text saved to the file, and terminal text
did not enter the editor. Capture:
`/private/tmp/term-input-native-k5fqc831/native-input.png`.
The fixture used a copied set of binaries under
`/tmp/terminator-cursor-verified-bin`: the shared `target/debug/terminator` had
been replaced by a normal build without test-support, which caused the earlier
capture runs to wait without processing fixture input.

With explicit user approval, one real Cursor "Reply exactly OK" prompt was
attempted in a temporary daemon-owned shell. Cursor detected its stored tokens
but rejected the login before any lifecycle hook or provider result ran:
"Your stored authentication is invalid. Please log in again."
The normal-config model-list command also required authentication. No credentials
were copied, printed or changed. The live callback check is blocked on user login
renewal; this is not a passing real-provider test. The local generated-hook and
Node-identity checks remain separate evidence.

A probe compiled the repository's exact `crates/daemon/src/notifications.rs`
module and observed its own test notification through macOS Notification Center.
Delivery and removal after the wait both passed. A separate-process observer
could not see the daemon's notification; its missing result did not establish a
delivery failure. This verifies the desktop delivery module independently of
Cursor's live callback. Notification clicks were not exercised.
The installed app's saved OS event selections already include completion.
The installed GUI and live daemon generations were not replaced or stopped.


## Native editor view moves — 2026-10-21

Editor drags now transfer from egui_dock to the workspace move path. A move
retains its source project, workspace group, leaf and tab index, so same-file
copies remain distinct. Drops support another workspace tab, the strip gap or
plus button, a split edge, and a position in a stacked tab bar. Escape cancels
a drag and restores the source workspace. Successful moves focus the moved
editor and save the resulting layout. Invalid source addresses leave the
layout unchanged.

Pane-header maps now enumerate leaves directly, so all same-file split views
keep drag handles. Menu detach/move/float actions retain the exact issuing tab.
Floating windows receive distinct viewport IDs; returning two windows of the
same file preserves both views. Closing a clean copy retains the shared buffer
and undo history until the last view closes. No persisted layout version or
daemon request changed.

Validation on macOS:

- App unit suite: 727 passed, four existing opt-in tests ignored. Six new
  checks cover same-file cross-workspace movement, plus/gap drops, Escape,
  stale sources and stack order, exact detach/float with unique windows, and
  undo history after closing a clean copy.
- A rebuilt native Glow GUI moved an editor onto another workspace tab and
  onto the plus button. The daemon snapshots after GUI exit confirmed the
  new saved group membership and view counts. Captures are
  `/private/tmp/term-input-native-c_aeny79/existing-tab.png` and `new-tab.png`.
- Workspace bins/examples built with all features. Strict workspace Clippy,
  formatting and whitespace checks passed. The development linker retained
  its large unwind-section warning.

All runtime checks used isolated temporary data and sessions. The installed
GUI and live daemon generations were not replaced. Dragging across native
windows remains unsupported for all pane types; the Float window and window
close/dock-back actions retain their existing role.


## Terminal input, native editor splits, and Cursor hooks — 2026-10-21

Plain Ctrl+C remains an interrupt with selected terminal text or a hovered path.
Copy uses Command+C on macOS and Ctrl+Shift+C on Linux. A terminal pointer press
transfers keyboard focus before reading keys. Native editor focus is registered
per view, including project/tab/leaf identity, and single editor leaves expose
the existing dock drag tab. The dock reports the leaf before assigning a body ID
so same-file editor copies do not share toolbar or source widget IDs.

Settings detection and hook installation now share the agent CLI lookup. Cursor
uses `cursor-agent`; a bare `agent` alias is accepted only when its resolved target
matches Cursor. Running Node launchers match the versioned Cursor entrypoint,
not arbitrary `index.js` files. Hook ancestry uses the same command-line matcher.

Validation on macOS:

- App/core/native-editor/integration unit suites: 1,038 passed, four existing
  opt-in tests ignored. Vendored terminal suite: 92 passed.
- Real-PTY integration passed, including execution of generated Cursor hook
  commands from an isolated shell: valid prompt response, completion/error
  inbox entries, and no extra notices for abort/end.
- An offline Node fixture at the Cursor versioned entrypoint was detected and
  its generated hook linked to the same live process before creating a
  completion notification. No provider or model call was made.
- A rebuilt native Glow window switched input from editor to shell and back,
  saved only editor input, delivered two Ctrl+C interrupts (including with text
  selected), and persisted an editor drag into the shell's dock leaf. Capture:
  `/private/tmp/term-input-native-jm77is8b/native-input.png`.
- The native hover-menu suite passed with the platform copy shortcuts,
  including selected text, hovered paths, field copy ownership, and a plain
  Ctrl+C delivered to the focused shell.
- Workspace bins/examples built with all features. Strict workspace Clippy,
  formatting, and whitespace checks passed. The linker reported its existing
  large unwind-section warning for the development GUI.

The supported Cursor user hooks were configured with the installed helper;
inspection returned configured. Cursor permission/question dialogs still have
no observational callback. Desktop completion banners depend on the user's
Completed selection under OS notifications. Live provider callbacks, visible
Notification Center alerts, and alert clicks were not verified. The installed
GUI and live daemon generations were not replaced or stopped; code changes
require an updated application. All runtime checks used temporary state.


## Host bounded-scrolling fixture race — 2026-10-17

Release attempt `run-iW5U2c` failed the host GUI stage. Ten cases failed once
while the Linux Docker stage ran concurrently; a clean eight-worker run passed
all of them except `scrolling-bounded`. That case sent its first wheel one
second after launch, and the wheel can be dropped before the first terminal
paint settles, so the recorded offsets were `[0, 8, 0]` instead of the required
`8, 0, 8` window. The check now anchors on the tab-return action and requires a
positive retained-history offset after the restore plus a final return to
recent output.

Eight focused reruns passed, and one full 21-case, eight-worker native suite
passed. `cargo fmt --all --check`, strict xtask Clippy, and `git diff --check`
passed. The release stage was not rerun; the working tree had unrelated
in-progress edits.

## Idle-close input-forwarding race — 2026-10-17

Release attempt `run-xGCV4s` failed `idle-close` for fish with
`Just-submitted command was closed`. The fixture closed a shell immediately
after the attachment acknowledged PTY input forwarding. Fish can still hold
that forwarded input before its foreground job exists, and the daemon cannot
see shell-buffered input. The case now starts a foreground `sh` job and waits
for the job's own output before requesting close. The marker is assembled from
`printf` arguments so the echoed command line cannot satisfy the wait.

Linux ARM64 release image: six sequential `idle-close` runs passed, including
fish. The artificial six-way parallel stress loop still shows unrelated
`failed to fill whole buffer` transport errors that also occur without this
change. macOS host `idle-close` passed zsh, bash, `sh` refusal, and the zsh
prompt framework (fish is not installed). `cargo fmt --all --check` and strict
workspace Clippy passed.

## Scripted clicks on first-frame popups — 2026-10-17

Linux release runs failed `workspace-tabs`, `ui-cleanup`, and
`terminal-actions` because a scripted click on a menu row could land on the
popup's invisible, non-interactable sizing pass, which is placed away from the
final menu position. Popup rows now record their fixture rect only outside a
sizing pass, so the click waits for the first real layout pass. The focused
`diagnostics::tests::sizing_pass_rows_wait_for_the_real_popup_layout` test
passed, and `cargo check -p terminator --features test-support --locked`
passed. Three full Linux `gui all` loops (21 cases, 8 workers, Xvfb + Glow)
passed with no failures, and the host `workspace-tabs`, `terminal-actions`,
and `ui-cleanup` cases passed. This changes fixture diagnostics only; user
input and popup rendering are unchanged.

## Unavailable session owner after update — 2026-10-17

The authentication-file status error now stays dismissed across project and
session changes, and after unrelated status errors. A different service path
still reports its own error. The focused
`dismissed_auth_error_stays_hidden_across_session_navigation` test passed.
All 33 `app::nav_04::tests::` tests, strict app-library Clippy, formatting,
and `git diff --check` passed.
This changes the GUI message only; it does not recreate an authentication file
or alter a live service.

Saved sessions from an unavailable owner no longer appear as running in the
project sidebar or status count. Closing such a pane removes its view without
attempting to stop the unreachable owner. Its saved record remains available
for guarded recovery; a reachable owner makes the session visible again.
The focused regression passed with `cargo test -p terminator --lib
unavailable_owner_stays_saved_but_disappears_from_running_sidebar --locked
--offline`. Formatting and `git diff --check` passed. The installed GUI and
the affected live service were not changed or tested.

## Markdown reading view and lazy Explorer — 2026-10-15

Native Markdown source now wraps within the split pane while keeping logical
cursor columns. Markdown preview uses a local 16-point reading font, 28-point
top heading, more spacing, and a 720-point reading column. Explorer enumerates
only visible directories and watches them without recursion. Its refresh does
not run Git status; the Git view keeps full status and recursive watching.
`cargo build --workspace --bins --examples --features terminator/test-support
--locked` passed. The isolated `cargo xtask gui markdown` fixture passed and
captured a larger preview at `/private/tmp/terminator-markdown-visual-20261015`.
The isolated `cargo xtask gui native-rename` fixture also passed and captured
the native context menu and wrapped Markdown split view at
`/private/tmp/terminator-native-markdown-menu-20261015/native-rename`.
`cargo clippy -p terminator --lib --locked -- -D warnings`, all 146
`terminator-native-edit` unit tests, six refresh tests, and 15 Markdown tests
passed. The real native fixture confirms the menu actions and captures the
wrapped source; it does not measure performance in the user's project.

## Explorer first listing — 2026-10-15

The production refresh now sends each bounded raw directory listing before
ignore checks finish. Explorer does not request Git status or line counts.
Git line counts use the filesystem worker, stop on cancellation,
and read at most 2 MiB from each regular untracked file. In this checkout,
`git status --porcelain=v1 -z --untracked-files=all` took about 0.01 seconds,
so it does not reproduce the reported delay. `cargo check -p terminator
--locked`, `cargo clippy -p terminator --lib --locked -- -D warnings`,
`cargo test -p terminator --lib directory_ --locked` (11 tests),
`cargo test -p terminator --lib merge_stats --locked` (1 test), and
`cargo test -p terminator --lib refresh::tests:: --locked` (5 tests), and
`git diff --check` passed. The new async test observes the directory update
before repository refresh. A live GUI in the affected project was not timed.

## Native Mermaid Markdown preview — 2026-10-15

Merman 0.9 renders valid Mermaid code fences on the Markdown CPU worker. The
preview uses the existing bounded SVG decoder and shows the source block when
rendering fails. The same path serves native, Neovim, and diff snapshots.
`cargo check -p terminator --locked`, `cargo clippy -p terminator --lib --locked
-- -D warnings`, `cargo test -p terminator --lib markdown:: --locked` (15 tests),
and `cargo deny check bans licenses sources` passed. The focused test confirms a rendered
flowchart, preserved surrounding text and links, GUI texture upload, and
source fallback. Native desktop appearance was not checked.

## Native Markdown preview and toolbar — 2026-10-15

The native editor now presents Markdown in Edit, Preview, or Split. The preview
uses the unsaved GUI buffer, and its status shows word and heading counts.
The native header uses frameless icon controls and a heading menu. The preview
column is centered at a readable width. `cargo check -p terminator --locked`,
`cargo clippy -p terminator --lib --locked -- -D warnings`, and
`cargo test -p terminator --lib markdown:: --locked` passed (11 tests).
`cargo test -p terminator-native-edit --lib --locked` passed (144 tests).
Split scroll positions follow the pane under the pointer by document fraction.
`cargo clippy -p terminator --all-targets --locked -- -D warnings` remains
blocked by 12 pre-existing unused-import warnings in unrelated test modules.
Native desktop appearance, input, and split scroll behavior were not tested.

## Windows release ZIP verification — 2026-10-11

Release run `38110971207`, Windows job `114387440022`, built the package
successfully, then failed during extraction with `tar: This does not look like
a tar archive`. Git Bash selected GNU tar, which cannot extract ZIP archives.
The release action now selects `$WINDIR/System32/tar.exe` explicitly and drops
the GNU-only `--force-local` option.

The exact archive-inspection script passed Bash syntax and ShellCheck checks.
Its Windows branch passed locally with macOS bsdtar standing in for Windows
tar, including paths with spaces and byte-for-byte extracted-file checks.
Missing executable, empty executable, missing README, and corrupt ZIP cases
all failed as required. This does not verify Windows execution; a new hosted
Windows build is still required. No release workflow was started.

## Developer Tools build recheck — 2026-10-10

After the reported Developer Tools grants, the original workspace/default
feature build at version 0.107.0 in the existing repository cache took 143.76 seconds, compiling
only the GUI. Cargo recorded 132.37 seconds in its library frontend and 10.17
seconds in the executable stage; total user/system CPU time was 11.91 seconds.
During that run, rustc showed about 2.1% CPU and syspolicyd about 116.5% CPU.
The next unchanged build took 0.66 seconds. A timestamp-only recheck of the
updater and GUI then took 29.96 seconds, followed by an unchanged build at
0.30 seconds. Source contents were not changed; timestamps were restored only
after confirming the files still matched their original hashes.
The version was subsequently bumped to 0.108.0 by separate release work;
these measurements do not cover that new package identity.

The earlier 223.14-second build also compiled the updater, so it is not a
matched before/after permission benchmark. The new measurements still show
a long mostly idle compiler phase; the permission change has not been proven
to remove the macOS policy delay. Logs and results are under
`/private/tmp/terminator-developer-tools-20261010-234438`.

## Grouped fixture builds and direct xtask execution — 2026-10-10

The local test script now builds workspace binaries/examples together with all
features after unit tests, then runs the existing xtask executable. CI E2E
builds daemon, hook, and xtask together; the E2E and native GUI wrappers use
the same direct runner. The runner preserves argument boundaries and the
fixture binary override, honors relative/absolute CARGO_TARGET_DIR paths, and
fails if xtask is missing. It does not invoke Cargo.

Shell syntax, ShellCheck, whitespace, and workflow YAML/command checks pass.
Eighteen isolated shell fixture cases passed on macOS with mock tools: default
and custom target paths with spaces, executable suffix fallback, missing binary,
argument forwarding, macOS/Linux wrapper paths, failure propagation through
tee, Linux window-manager cleanup, one grouped build, headless behavior, and
unit/build/fixture failure boundaries. Evidence is under the path recorded in
`/tmp/terminator-built-xtask-regression-root.txt`; the test runner is
`/tmp/terminator-built-xtask-regression.py`.

Both grouped build commands passed in the previous isolated Rust source
snapshot. The current shell runners were copied there for real fixture checks.
Real-daemon integration passed, as did idle-close for zsh, bash, sh refusal, and
the zsh prompt framework; fish was not installed. The macOS native file-close
fixture passed through the updated CI wrapper, with captures under
`/private/tmp/terminator-built-xtask-native/terminator-native-gui/file-close`.
Logs are `/tmp/terminator-built-xtask-integration.log`,
`/tmp/terminator-built-xtask-idle-close.log`, and
`/tmp/terminator-built-xtask-native-file-close.log`. The real fixtures required
execution outside the sandbox because it blocked daemon IPC startup.

The full Rust unit/native suite and hosted CI were not rerun. Linux wrapper
control flow was simulated; this is not a Linux desktop run.

## Packed versus unpacked GUI debug symbols — 2026-10-10

A frozen source copy and separate fresh target directories built the full
default-feature GUI with Rust 1.97.1 on macOS, debug=1 and incremental enabled.
Only split-debuginfo differed. All 12 sequential builds passed. Cold builds took
28.68 seconds unpacked and 32.00 seconds packed. Three small GUI-library edits
took 3.87/1.93/1.80 seconds unpacked and 4.92/4.84/4.77 seconds packed. Final
unchanged builds took 0.31/0.25 seconds and performed no compilation.

Packed reduced final target files from 10,213 to 6,364 and debug/deps object
files from 3,852 to zero. Allocated size, counting hard-linked inodes once,
fell only from 3.167 to 3.041 GiB (about 4%). The extra edit time was mainly
in the executable stage, which also packages debug symbols for packed builds.
LLDB resolved GUI source breakpoints for both outputs. Separate panic fixtures
retained function names and source lines in both modes.

Recommendation: retain unpacked for development; the measured median small
edit was 1.93 seconds unpacked versus 4.84 seconds packed. No profile setting
was changed. Evidence and limitations are in
`/private/tmp/terminator-packed-profile-20261010-231439/REPORT.md`, with raw
results, logs, and Cargo timing reports alongside it. This is a local GUI-build
comparison, not a Windows/Linux, native runtime, test-profile, or Developer
Tools permission comparison. Cold cases ran once; other build activity and
OS cache/security state can affect timings.

## CodeDiff build invalidation — 2026-10-10

An isolated fixture copied the daemon build script and vendored CodeDiff tree,
then ran 15 Cargo build cases on macOS. Documentation and upstream test edits
left all generated output timestamps unchanged (0.027 seconds, with no rebuild).
Native source, header, included utf8proc data, VERSION, and Lua/plugin asset
changes still triggered builds. Added and removed assets updated the manifest;
unchanged version.h and review_assets.rs contents retained their timestamps.
Invalid native source failed as expected, and the restored source built again.
The final unchanged build took 0.028 seconds. Fixture cases and logs are under
the path recorded in `/tmp/terminator-codediff-regression-root.txt`; the runner
is `/tmp/terminator-codediff-build-regression.py`.

The daemon build, daemon Clippy for all targets with warnings denied, isolated
fixture Clippy with workspace lints, formatting, and whitespace checks pass.
This fixture covers host build
invalidation and generated files; it does not verify Windows/Linux execution
or native Neovim behavior.

## Release CI failures in run 38077109878 (2026-10-10)

The Windows checks job failed during parallel action setup because the runner
could not open its shared `event.json`. The checks job now runs its steps
sequentially. Scorecard supplied identical `automationDetails.id` values in
both reports, overriding the upload action's distinct categories. Report IDs
now retain their check group with a stable, distinct report prefix. Applying
the workflow's normalization to the failed run's actual SARIF artifacts retains
all 63 findings and produces five unique run IDs.

The macOS clean-close fixture created two editors from two scheduled clicks.
Those clicks cannot reliably stay within the double-click interval on a slow
renderer. The native close fixture now opens once, checks that exactly one
editor starts, and checks that no editor stays live after close. Rapid-repeat
suppression remains covered by the focused app unit test, which also checks
that a later click can open another editor.

The rapid-repeat unit regression and isolated native file-close fixture pass
locally on macOS. The native fixture covers clean close, Cancel, Save and close,
Discard, unchanged shell PIDs, and preserved layout. Captures and logs are in
`/tmp/terminator-ci-after-final/file-close`. Workflow validation passes with
actionlint on temporary copies that flatten the remaining parallel groups.
Formatting and whitespace checks pass.
Hosted Windows setup and GitHub SARIF acceptance require a new Actions run.

## Five-worker quiet GUI execution and macOS Spaces (2026-10-10)

Scripted GUI fixtures now default to five workers, scheduled through Rayon's
bounded thread pool. `--jobs 1` preserves serial execution; accepted worker
counts are 1–16. Each case retains its isolated daemon, paths, and screenshots.
All failures are collected. Single-case and explicitly visible suites run on
the calling thread; visible multi-case suites require `--jobs 1`.

Window inactivity alone did not prevent macOS Spaces switching. Quiet
test-support builds now use Winit's accessory activation policy and disable
activation ignoring other applications at event-loop startup. The vendored
egui-winit test-support adapter ignores later Focus/RequestUserAttention
commands only for background captures. Explicitly visible fixtures preserve
native activation. The upstream patch is documented in the vendor UPSTREAM.md.

Validation: all 19 GUI cases pass concurrently on macOS in 69.996 seconds.
The public AppKit Spaces observer records zero active-Space changes; 1,178
foreground/window samples record zero fixture activations and a peak of five
visible fixture processes. Evidence is under `.artifacts/quiet-gui-five-workers/`.
All 19 cases also pass with five workers on native ARM64 Linux under
Xvfb/D-Bus/Openbox. All 63 macOS and 66 Linux xtask tests pass via nextest.
Invalid worker counts and visible parallel suites are refused before launching
a GUI. Strict app/xtask Clippy, workspace/vendor formatting, and whitespace
checks pass. This is one timing measurement, not a serial/parallel benchmark.
macOS native-input/visible Metal execution still needs a dedicated desktop.

## Nextest workspace test runner (2026-10-10)

`sh scripts/check.sh test` now runs nextest with a CI profile, then Cargo
doctests. Retries are disabled and all failures are collected. CI installs
nextest 0.9.140 and uploads JUnit reports; both Linux image architectures use
checksum-pinned prebuilt binaries. Release preflight checks nextest availability.
Coverage, real-PTY, and GUI tasks keep their separate execution paths.

During this change, complete nextest checks pass on macOS (1,076 tests) and
native ARM64 Linux (1,074 tests), with four skipped tests per platform and
separate doctests passing. Nextest exposed an orphaned sleep process in the
session-leader fixture; using `exec sleep` preserves identity and permits full
cleanup. The later macOS run reports no leaks. Warm macOS commands measured
15.072 seconds for Cargo versus 12.328 seconds for nextest, about 18% less wall
time for test execution. The initial 123-second Cargo run had startup costs and
is excluded from the comparison. Data: `.artifacts/nextest-benchmark/results.json`.
Compilation speed and hosted Windows execution were not established by this
benchmark. CI syntax was checked with actionlint using a temporary flattened
copy because actionlint does not recognize the existing parallel-step syntax.

## Background and isolated native GUI samples (2026-10-10)

An opt-in `TERMINATOR_TEST_QUIET_CAPTURE=1` mode removes the visible-capture
and foreground overrides from shared macOS scripted captures. Existing
background activation, mouse passthrough, bottom window level, and occluded
UI passes remain active. No renderer fallback is added.

With the explicit Glow renderer, smoke (six sessions), workspace-tabs, and
file-close all pass, including fresh screenshots and existing layout, PID,
save/cancel/discard assertions. A read-only AppKit/CoreGraphics monitor samples
foreground PID and fixture window metadata at roughly 50 ms intervals. Across
899 observations of ten fixture processes, none became foreground; the
foreground PID stayed constant. Every observed on-screen fixture window used
level -1, below ordinary windows. The smoke screenshot was visually inspected
and contains rendered terminal/editor content. This sampling does not prove
that a shorter-than-sample activation cannot occur or validate mouse routing.

A separate Wgpu smoke sample fails with `Missing fresh native capture`.
Its Apple M5 Max Metal adapter repeatedly reports `Occluded`; 243 focus
observations also show no fixture foreground activation. This is explicit
negative evidence: quiet Metal capture is not validated by the Glow result.

The native-input `window-controls` sample passes inside native ARM64 Linux
Docker with Xvfb, D-Bus, and Openbox. It checks real drag/resize, maximize,
minimize/restore, file selection/cancellation, folder selection, and native
close while preserving the shell. Initial attempts exposed three fixture
issues: Xvfb startup as container PID 1 (resolved by Docker `--init`), a stale
minimize coordinate at a button boundary (corrected from x=52 to x=40), and
the screenshot deadline closing a keep-open fixture mid-picker (the test-only
deadline now honors `TERMINATOR_TEST_KEEP_OPEN`). Existing real-input and PID
assertions remain required. No macOS native-input test was run on the host.

No local macOS VM tool or configured VM was found. The macOS VM sample remains
untested pending an existing VM/remote Mac or a setup choice. Linux isolation
does not establish macOS focus, native-picker, or Metal behavior.

Strict app/xtask Clippy with test-support, formatting, and whitespace checks
pass. Evidence, monitor source, logs, and screenshots are retained under
`.artifacts/gui-isolation-sample-2026-10-10/`; no fixture auth/state files were
copied there. Quiet capture is experimental and opt-in; the complete suite
has not been run in that mode. Nextest migration was not started.

## Native-editor Windows test fixtures (2026-10-10)

Release run `37999768976`, Windows job `114054753486`, passed build and Clippy
but failed three native-editor tests (131 passed). The file-finder assertion
assumed `/` separators, the file-URI fixture used a Unix-rooted `/tmp` path,
and the PATH fixture omitted Windows' executable suffix.

Tests now construct the expected display path with native path joins, create
the URI from the platform temporary directory, and include `EXE_SUFFIX` in
the fake server filename. Executable comparisons canonicalize both paths so
PATHEXT casing does not cause a false mismatch. URI assertions retain special
character encoding and path round-trip checks, and reject relative paths,
non-file schemes, and malformed URIs. Runtime finder and LSP code is unchanged.

Validation: all 134 native-editor tests pass locally on macOS. Strict native
editor Clippy and the complete workspace Windows-target Clippy pass, including
test targets. Formatting and whitespace checks pass. These checks do not
execute Windows binaries; a fresh Windows job must confirm runtime results.
Logs: `/tmp/terminator-native-edit-portability-{tests,clippy,windows-clippy}.log`.

## Scorecard analysis on release tags (2026-10-10)

Release run `37999768976`, job `114054752994`, failed at Scorecard option
validation: `only default branch is supported`. The run was dispatched on
`v0.103.0`, commit `f757ab017f9a00ed6ddf904b74b648795c0962da`.
The pinned scorecard-action v2.4.4 rejects non-default refs before consulting
its publishing option, so disabling publication alone cannot fix tag runs.

The reusable workflow now runs the official Scorecard 5.5.0 CLI, matching
the action's core version. The Linux archive is pinned with its upstream
SHA-256 digest. A commit-specific scan covers nine checks on `github.sha`;
a separate scan covers the nine repository-level checks against current
settings/history. Both use the original action's SARIF policy, copied with
its license notice into `.github/scorecard-policy.yml`. Both reports are
saved as artifacts and uploaded with separate code-scanning categories.
The unused OIDC permission is removed from caller and callee. Tag scans do
not publish to the public Scorecard badge/API service.

Validation: the checksum-verified Linux CLI successfully scans the failed
release commit and the live public repository with read-only API access.
Both outputs parse as SARIF 2.1.0; their rule sets cover all 18 checks.
Reports are under `/tmp/terminator-scorecard-check/`. The Scorecard workflow
passes actionlint 1.7.12 and its shell passes `bash -n`. The caller passes
actionlint after flattening its existing parallel step group in a temporary
lint copy: that actionlint version does not recognize GitHub's newer parallel
step syntax. Actual caller concurrency is unchanged. Whitespace checks pass.
GitHub-hosted execution, artifact upload, and code-scanning upload of the new
workflow have not been run; rerunning the old tag retains its old workflow.

## Fish idle-close and real child-process checks (2026-10-10)

Release attempt `run-70HVaP` failed on the initial fish shell. The same failure
was reproduced in the cached native ARM64 Ubuntu release image. Fish starts
`create_manpage_completions.py` in the background for a fresh profile; a probe
confirmed that Python child and its later zombie state. Separately, sysinfo's
default Linux inventory lists worker threads as children, so fish's own
threads can also cause a false busy result.

The fixture now creates an empty generated-completions cache in its isolated
XDG data directory before starting fish. Core idle-close inventories exclude
thread task entries while preserving real child processes and all existing
identity, wait-state, agent, and generation checks. A Linux regression creates
a live thread and child process and verifies that only the child is included.
The stopped-job fixture uses fish's `$last_pid` and requires an output marker
after successful SIGSTOP delivery; other shells retain `$!`.

Validation: all 113 core tests and strict core Clippy pass on native ARM64
Linux. Idle-close passes for zsh, bash, fish, unsupported sh refusal, and the
zsh prompt framework, including foreground/background/stopped jobs. The full
Linux real-PTY integration suite passes. macOS idle-close passes for zsh,
bash, sh refusal, and the prompt framework; fish is not installed on the host.
Strict macOS core/xtask Clippy, formatting, and whitespace checks pass.
Logs: `/tmp/terminator-fish-{baseline,fixed-linux,fixed-macos,clippy}.log`.
The complete release, GUI, packaging, and coverage stages were not rerun.

## Native Linux process identity on Apple Silicon (2026-10-10)

Release attempt `run-o99Tit` used an x64 Linux container on an ARM64 Docker
server. A fresh probe confirmed `/proc/$$/exe` resolves to
`/run/rosetta/rosetta`, not bash. The existing idle-close executable-identity
check correctly returned unknown and preserved the shell.

The release runner now selects the Docker server's native ARM64 or x64
platform. Unsupported architectures stop the run. Explicit images with the
wrong architecture fail before host tests. Image fingerprints include the
platform, Cargo build volumes are separate per architecture, and results
record the selected platform. The Ubuntu Dockerfile selects pinned,
checksum-verified ARM64/x64 tools and installs zsh and fish alongside bash.
Core shell identity and idle-close refusal checks are unchanged. Local ARM64
coverage does not establish GitHub x64 behavior.

Validation: 61 macOS xtask tests, strict xtask Clippy, formatting, and whitespace
checks pass. New tests cover architecture aliases/refusal, platform-specific
image keys, ARM64 build/runtime commands and cache, and early refusal of an
emulated explicit image. Docker's installed frontend parses the architecture
stages. The existing native ARM64 `rust:1.97.1` image builds the fixture binaries
and passes bash idle-close, unsupported-shell refusal, and the complete
real-PTY integration suite. Its zsh/fish cases are skipped because that
validation image does not contain those shells.

The complete new Ubuntu ARM64 image remains unverified: Docker Hub returned
HTTP 504 fetching the Dockerfile frontend. Linux native GUI, packaging, and
coverage were not run. Logs: `/tmp/terminator-native-linux-{runtime,tests,clippy}.log`.

## Local Linux image reuse during registry outages (2026-10-10)

Release attempt `run-gW6muD` failed during Docker Hub authentication with
HTTP 500. A direct image-build check also failed with HTTP 504, before any
Linux tests ran. Previously every release invoked Docker BuildKit, which can
contact the registry even when installation layers are cached.

The automatic image tag now hashes the Dockerfile, Rust version, required
components, and platform using SHA-256. An exact local match skips the build
and records a cached result. Setup changes select a new tag. The explicit
`--rebuild-linux-image` option invokes the build again. `--linux-image IMAGE`
selects an existing local image explicitly, bypassing recipe matching; a
missing selected image stops the run. Container execution uses `--pull never`.

Validation: 58 macOS xtask unit tests pass, covering local reuse, cache-key
changes, explicit rebuilds, build failure, and present/missing explicit images.
Strict xtask Clippy, formatting, and whitespace checks pass. The existing
`terminator-release-check:rust-1.97.1` image starts with `--pull never` and
`--network none`; Rust 1.97.1, audit 0.22.2, deny 0.20.2, llvm-cov 0.8.7, and
Neovim 0.11.6 report their expected versions. Building the new automatic tag
remains unverified because Docker Hub authentication failed. Full release
checks were not rerun; the separate Rosetta idle-close limitation remains.
Unit and Clippy logs: `/tmp/terminator-image-cache-{tests,clippy}.log`.

## Relaunch fixture waits for process output (2026-10-10)

Release attempt `.artifacts/releases/run-wRovWD` failed because the timeout
case checked the relaunch marker immediately. The hook returns after spawning
the replacement process; the process can still be writing its marker.
Both relaunch cases now use the existing five-second bounded wait. The timeout
case also checks the isolated data/runtime paths and cleared session variable.
Removing the old marker must succeed, and a wait failure includes `restart.log`.
Production shutdown deadlines and daemon-preservation checks are unchanged.

Validation: complete real-PTY integration passes on macOS and linux/amd64.
All 54 macOS and 57 Linux xtask unit tests pass, including delayed marker output
and rejection of missing/incomplete output with child-log diagnostics.
Strict xtask Clippy, formatting, and whitespace checks pass. Logs:
`/tmp/terminator-relaunch-{macos,linux,unit,clippy}.log`.
This does not validate the complete release flow. The separate Linux idle-close
process-identity failure under x64 Rosetta emulation remains unresolved.

## Worktree-removal fixture readiness (2026-10-09)

Release attempt `.artifacts/releases/run-5bzPCk` stopped in the cross-project
worktree-removal fixture. The failure was reproduced in the linux/amd64
container. Its PTY input contained the complete `CROSS_PROJECT_READY` marker,
so input echo could satisfy the wait before `stty -echo` and `cd` executed.
The removal could therefore run while the process was still outside the
checkout. The old command also emitted readiness after a failed `cd`.

The CLI, cross-project, child-ready, and child-stopped signals now concatenate
quoted marker fragments at shell execution time. Full markers cannot appear
in input echo. Directory changes must succeed before readiness is emitted;
the child's marker follows its own `cd`, while its parent first returns to
the original repository. Removal assertions still require the strict process
cwd refusal, preserved checkout/registry/branch, and successful removal only
after processes leave and the Git lock is cleared. Production guards were
not changed.

Validation: the complete real-PTY `cargo xtask integration` suite passes on
Linux and macOS. All 52 macOS xtask tests pass, including two new regressions
that execute the marker commands and reject readiness after failed `cd`.
Strict xtask Clippy, formatting, and whitespace checks pass. Logs are
`/tmp/terminator-worktree-{linux-baseline,linux-fixed,macos-fixed}.log`.

The next Linux step, `idle-close`, exposed a separate emulation limitation.
An actual process probe returned `/run/rosetta/rosetta` for `/proc/$$/exe`
while `uname -m` reported x86_64. The strict shell-identity guard returned
`unknown: Shell executable changed`, so the idle-close fixture did not pass.
No identity guard was weakened. Linux native GUI, packaging, and coverage
steps were not reached in this follow-up run. Native Linux runtime execution
is needed to verify the expected executable identity without emulation.

## Queued-update acknowledgments in GUI tests (2026-10-09)

Release attempt `.artifacts/releases/run-ctUXDP` saved test preferences before
the queued successful attention-migration acknowledgment had been processed.
The navigation/exit tests now use a test-only update barrier: they append an
acknowledgment to the same local queue and pump the normal budgeted dispatcher
until it arrives. This proves that earlier events were handled even when the
expected outcome is no state change. Production still limits each pass to
64 items or 2 ms; the barrier variant and helper are excluded from normal
application builds. Fixtures that replace the update receiver also pair it
with the matching sender where the barrier is used.

The attention-migration fixture now controls its job channel and injected
acknowledgments. It checks no duplicate request while pending, rejection
without setting the marker, a retry with a newer request timestamp, persisted
success, and preservation of later user choices without another migration.
It no longer relies on a request timestamp being less than one second old.
A new regression queues 256 updates, confirms one frame cannot acknowledge
them all, then checks that the barrier drains them without changing their
result. Remaining direct single-pass navigation and exit drains were migrated
to the same helper instead of fixing only the reported assertion.

Validation: full Cargo workspace suites passed on macOS (1,063 tests) and in
the cached linux/amd64 Ubuntu container (1,060 tests); each had 4 ignored and
0 failed. The strengthened migration timestamp check was also rerun on both
platforms. Strict workspace Clippy with all targets/features, formatting, and
whitespace checks pass. Logs: `/tmp/terminator-update-barrier-macos-workspace.log`,
`/tmp/terminator-update-barrier-linux.log`, and
`/tmp/terminator-migration-clock-{macos,linux}.log`. No native GUI fixture
commands or production release were run for this test-only change.

## Linux release test failures under amd64 emulation (2026-10-09)

Release attempt `.artifacts/releases/run-M3cVtF` reported seven application
test failures. A baseline in the cached Ubuntu linux/amd64 container reproduced
the strip, spawn, and radio failures and also exposed a race in the negative
radio deadline test. The selected-project and image-placement failures were
intermittent instances of the same single-update-pass assumption.

The five navigation tests now use the existing bounded `pump_until` helper
before asserting their results. Production still processes at most 64 items
or 2 ms per pass; tests wait through frames instead of expecting an entire
queue to drain at once. Original placement, project, layout, and identity
assertions remain. The invalid-interpreter test accepts an immediate spawn
error or a failed child reported by the completion callback, with a bounded
wait; a successful child still fails the test.

Radio negative fixtures withhold headers or body data until the deadline
result is known. This removes the race between a late executor and a finite
server sleep. An outer test deadline and explicit server cancellation prevent
hangs if enforcement regresses. The healthy fixture allows a slower handshake
and reads, still transfers all four bytes, and asserts that the transfer lasts
longer than one read deadline. Production timeouts and retry behavior are
unchanged; no tests were disabled.

Validation: `cargo test --workspace --all-features --locked` in the cached
Ubuntu linux/amd64 image passed 1,059 tests, with 4 ignored and 0 failed.
The macOS application suite passed all 643 active tests, with 4 ignored.
Strict application Clippy with all targets/features, formatting, and whitespace
checks pass. Logs: `/tmp/terminator-linux-failures-baseline.log`,
`/tmp/terminator-linux-workspace-fixed.log`, and
`/tmp/terminator-linux-failures-macos-tests.log`. This verification covers
Cargo tests; separate Linux real-PTY and native GUI commands were not run here.

## Release lock recovery after process exit (2026-10-09)

The directory-based release lock could remain after interruption and block
the next run. No current release process was found, and the empty legacy
`.artifacts/release.lock` directory was removed with `rmdir`.
The release flow now holds an exclusive fs2 lock on a persistent file at
that path. It locks before changing the owner PID text and never unlinks the
file, avoiding separate-inode races. Normal drop explicitly unlocks it;
the OS releases it after forced process termination. Legacy directories
remain a blocking error instead of being silently removed while an older
release may still be running.

All 50 xtask tests pass. Coverage includes competing callers without owner
file changes, release on drop, a real child process holding the lock and
being forcibly killed, reuse of the existing file, and refusal to bypass a
legacy directory. The current release executable also acquired the actual
repository lock twice and stopped at a deliberately unconfigured Windows
preflight, without running tests, bumping versions, committing, or pushing.
Strict xtask Clippy, formatting, and whitespace checks pass.

## Cached Linux release image (2026-10-09)

The Ubuntu 24.04 test image imports the installed Rust 1.97.1 toolchain from
the official `rust:1.97.1-slim-bookworm` image. Required components come from
the repository toolchain file, plus LLVM tools for coverage; rust-analyzer
is installed in the image instead of fetched by each fresh container.
Audit 0.22.2, deny 0.20.2, coverage 0.8.7, and Neovim 0.11.6 use pinned
upstream archives with published SHA-256 checksums. Each Cargo tool has an
independent stage, and no Cargo tool is compiled during image setup.
An empty build context isolates dependency layers from source changes.
Cargo target, registry, and Git directories use separate persistent volumes.

Actual linux/amd64 Docker validation on this ARM Mac: the final image build
took 29.50 seconds using already-provisioned Ubuntu/Rust setup layers. The
identical repeat took 1.53 seconds, with every installation step cached.
A different Dockerfile/context path also reused the layers in 1.41 seconds.
These are warm-cache measurements, not clean-host provisioning times.
Fresh containers with networking disabled successfully ran Rust, Cargo,
rustfmt, Clippy, rust-analyzer, audit, deny, coverage version checks, and
headless Neovim using the repository toolchain file. A small Rust fixture
built offline in two fresh containers sharing a target volume: 0.95 seconds
for the first build, then `Fresh` and 0.12 seconds for the second.

All 47 xtask tests pass, including component/config validation and assertions
for the empty Docker context, read-only source, and persistent cache volumes.
Strict xtask Clippy, formatting, and whitespace checks pass. Logs are under
`/tmp/terminator-linux-image-*.log`. The application Linux suite was not run
as part of this image/cache check.

## Native release fixtures and removed session records (2026-10-09)

Release attempt `.artifacts/releases/run-z1DCfX` stopped in `workspace-tabs`
because its close check called `session()` after the daemon had removed the
ended editor. Fixture close checks now accept an ended or removed record.
Two regressions verify both outcomes and reject running, stopping, unknown,
or incomplete records. Workspace, editor, Markdown, and review fixtures use
the shared check; their file-content, layout, and shell-identity checks remain.

The complete native run exposed other outdated fixture assumptions. Settings
and History now open through the toolbar overflow menu. Preference assertions
use the current lowercase serialized names. The History fixture records a
resume handle so its ended shell remains available; it does not launch an
agent. External-editor checks require exit code 7 and stderr with the current
error wording. Diff fixtures select the viewer through Settings and use
`Open changes`; the legacy fixture explicitly selects Neovim and verifies
native fallback without unsupported requests or extra PTYs. Native diff
inventory is compared after the closed review has been removed.

Validation: all 45 xtask tests pass. All 19 cases in `gui all` passed locally
with Glow, using the initial full run and focused reruns after fixture fixes.
Screenshots and logs are under `/tmp/terminator-pruned-sessions-native`;
suite logs are `/tmp/terminator-pruned-sessions-native.log` and
`/tmp/terminator-pruned-sessions-remainder-v*.log`. Strict xtask Clippy,
formatting, and diff whitespace checks pass. No release was published.
Linux and Windows native execution remain unverified.

## Release automation moved to xtask (2026-10-09)

The local release flow, Windows SSH runner, platform checks, version bump,
and regression tests now live in `crates/xtask/src/release/`. The shell entry
points call `cargo xtask`; the three release Python files were removed, and
the Linux release image no longer installs Python for these tasks.
The existing `git-release.sh` default `--skip-windows` is preserved. Direct
`cargo xtask release` requires Windows configuration or an explicit skip.

Validation: all 43 xtask tests pass, including 28 release regressions using
temporary source repositories and local bare remotes. These cover preserved
staged/unstaged/deleted/untracked files, failure isolation, concurrent edits,
commit-hook changes, atomic push rejection, dispatch retry instructions,
explicit Windows skips, Docker's read-only source mount, Windows artifact
retrieval after failure, and version/lockfile validation with retained TOML
comments. Strict xtask Clippy, workspace formatting, shell checks, and diff
whitespace checks pass. No real release or version bump was performed.
Actual Docker and Windows execution remain unverified for this port.

## Release run 37962988746: Windows locks and macOS file-close (2026-10-09)

The failed run used local HEAD `b514ec05bf2091c333361686fb067ddafb8d36d6`.
Two jobs failed: Windows workspace tests and the macOS native file-close
fixture. Linux checks, coverage, real-PTY integration, and native fixtures
passed in that run.

The Windows failure was
`shutdown::tests::failed_gui_checkpoint_sends_no_session_stop_or_daemon_shutdown`.
The shutdown helper treated only `ErrorKind::WouldBlock` as lock contention.
fs2 returns Windows `ERROR_LOCK_VIOLATION`, which need not have that kind.
It now compares the OS error to `fs2::lock_contended_error()`. New tests cover
an actual held lock, acquisition after release, platform contention errors,
and preservation of permission errors. The existing failed-save test still
checks that no daemon stop/shutdown request is sent; its assertion now includes
the actual error chain.

The macOS artifact reported `Save-and-close lost buffer`, but its screenshot
showed the unsaved buffer still open. Fixture actions could use rectangles
from hidden or disabled controls after Cancel. Recorded targets now carry the
rendered frame number, and disabled close-bar responses remove their targets.
Synthetic input waits for a current enabled control. New tests cover hidden
and disabled controls. Existing native saved-text, editor-exit, Cancel,
Discard, and shell-preservation assertions remain in place.

Local evidence: all 17 hook tests pass. Both release-gating native macOS
fixtures (`file-close` and `focus-editor-close`) pass with Glow and isolated
state; artifacts are under `/tmp/terminator-ci-fix-native/terminator-native-gui`.
The full workspace suite passes: 1,027 tests passed, 4 ignored, 0 failed.
Workspace Clippy with all targets/features and warnings denied, formatting,
and whitespace checks pass. The suite ran with isolated state outside the
sandbox because socket-binding fixtures receive EPERM inside it.
Fresh Windows runtime and hosted-run verification remain pending.

Job `113930313193` was checked again against its downloaded log. A fresh
test-support build and both native macOS fixtures pass on the current local
tree, headed by `ae728600e15383d04c4d9315c09b9cea2d97d29c`. Their logs and
screenshots are under `/tmp/terminator-requested-macos-job-check`.
GitHub master was read back and still points to the failed run's `b514ec0`;
the committed fixture-input fix is local. A new release must include that
fix; rerunning the old job still tests the old revision.

## Local release flow (2026-10-09)

`git-release.sh` now tests a versioned source copy before it changes the real
checkout, compares the staged/committed tree to that copy, atomically pushes
the branch and tag, and dispatches Release from the tag. Shared local checks
include workspace tests, Unix PTY/native fixtures, and release packaging;
Linux adds coverage. Windows execution uses a configured SSH host or runner.

Validation: 17 offline regression tests pass in disposable repositories.
They cover preserved staged/unstaged files, failed checks, source changes,
existing tags, wrong branches, commit-hook changes, rejected atomic pushes,
tag-based dispatch, dispatch retry instructions, retained failure logs, and
Windows artifact retrieval after test failure. ShellCheck, Python compilation,
and diff whitespace checks pass. No real release, commit, or push was made
from this repository. The application suites and Docker image have not been
run through this new flow. Windows needs a configured host; Docker socket
access is restricted in this session. Local Zig is 0.16.0; the existing
Windows cross-compiler shims require 0.14.x. These runtime checks remain
unverified until their prerequisites are available.

## Windows daemon test failures (2026-10-09)

Release run `37960253513`, job `113921055276`, failed the notification POST
and staged/working review tests on `windows-2025`. Daemon notification delivery
now uses `NUL` on Windows. The review fixture uses a valid Windows filename
while retaining spaces, shell metacharacters, and Unicode; Unix keeps the pipe
character. Fixture repositories disable `core.autocrlf` for exact byte checks.

Validation: all 48 daemon tests passed on macOS with all features, including
the local HTTP POST and all review snapshot tests. Strict daemon Clippy,
formatting, and diff whitespace checks passed. Windows-target Clippy could not
complete because the local C toolchain lacks Windows headers (`stdlib.h` while
compiling bundled SQLite). Windows execution requires a fresh CI run.

## Windows core test failures (2026-10-09)

Release run `37957301908`, job `113911078781`, failed 27 core tests on
`windows-2025`. Core IPC fixtures now use the Windows temporary directory while
retaining short Unix socket paths. The crash retention fixture opens files with
write access before setting timestamps. Executable lookup compares canonical
paths so Windows extension case does not change the assertion.

Git worktree commands use `dunce` to simplify Windows verbatim path prefixes at
the subprocess boundary and when matching created checkouts against Git output.
Regression fixtures pass standard canonical paths to Git helpers and still check
that dirty and locked worktrees, file contents, and branch references survive.

Validation: all 128 core tests passed on macOS with all features; all three
worktree tests passed again after the final path change. Strict core Clippy,
strict Windows-target workspace Clippy (all targets and features), formatting,
and diff whitespace checks passed. Cross-target checks do not execute Windows
binaries. Windows runtime validation requires a fresh CI run; no release was
published.

## Windows CI test portability (2026-10-09)

Release run `37954331518`, job `113900943582`, failed 30 app tests on
`windows-2025`. Fixtures now use absolute paths with platform drive prefixes,
file URLs derived from those paths, native executable names, a real available
executable, and the Windows temporary directory. Unix socket fixtures retain
short `/tmp` paths. Git fixtures set `core.autocrlf=false` locally; the diff test
uses a legal Windows filename while retaining shell metacharacters and Unicode.
All affected tests remain enabled on Windows.

Notification POSTs use Windows `NUL` instead of `/dev/null`. Catalog migration
flushes copied files and the temporary database through writable handles; parent
directory syncing remains Unix-only. The blocking Git context fixture now
canonicalizes the Git root, matching the asynchronous implementation and Windows
filesystem paths with verbatim prefixes.

Validation: all 1,022 workspace tests passed on macOS (four ignored), including
641 app tests. Strict workspace Clippy and strict Windows-target workspace Clippy
passed. The latter includes all
targets and features; it does not execute Windows binaries. A fresh Windows CI
run is still required. No release was published.

## Attachment and quit after service loss (2026-10-09)

Read-only inspection found the registered active daemon PID absent, its auth file
missing, and two sessions still recorded as running. Aggregate snapshots returned
saved state successfully. The GUI treated that response as a live connection,
and startup could hide a failed activation behind the same saved response.

The GUI now checks active-owner health, stops attachment attempts against an
unavailable owner, and resets attachment failures when that owner returns. A
background check every five seconds also runs after unchanged snapshots. Recovery
requires kernel proof that the recorded daemon process is gone and the existing
owner-lock checks. It marks old sessions interrupted and starts an empty service;
it does not restart saved commands. Quit performs the same recovery check before
saving and omits transient focus updates for unavailable or interrupted sessions.
Focus and heartbeat failures cannot veto closing after durable writes succeed;
layout, project-selection, and preference write failures still cancel closing.
Authentication read errors now identify the missing file without showing tokens.

The connection regression failed before the fix. The real-daemon regression
`cargo test -p terminator --lib dead_service_recovers_attachment_and_exit_checkpoint
--all-features --locked --offline -- --ignored --nocapture` passed. It kills only
an isolated fixture daemon, removes its auth file, verifies recovery and preserved
session identity, attaches a new PTY, and verifies layout and preference writes.
It requires prebuilt workspace binaries. Tests also verify that missing auth does
not recover a live process and that failed activation remains an error.
The workspace suite passed 1,021 tests. After the heartbeat regression was added,
the final app suite passed 641 tests (four ignored, including this separately run
real-daemon case). Strict workspace Clippy and the final app Clippy check passed,
as did the workspace build, formatting, and diff checks. No installed app or user service was
replaced. Native GUI rendering was not tested for this change.

## New-tab directories, file-close focus, and deleted worktrees (2026-10-09)

Ordinary workspace and IDE-strip tabs start at their project's root, including
managed worktree roots. Splits retain the live shell's directory. File editors
opened through Explorer use the project root. Ended shells cannot supply remembered
directories. Removed worktrees cannot be selected or create sessions, even with
an explicit directory outside the deleted checkout. Explicit Add project clears
the removal marker when the folder has been restored.

The GUI checks project directories on a background worker once per second,
including during unchanged daemon snapshots. Missing folders without live sessions
leave the selectable project list; restored folders return. Live sessions remain
accessible, but new tabs are blocked until their project folder exists. These
checks do not delete persisted projects, layouts, or session history.

File tabs retain the originating workspace-tab identity across reordering and
layout reload. Closing an active file returns to that tab's current pane focus;
closing a background file keeps the current selection. A removed origin uses
the existing neighbor fallback. Older layouts load without the optional return map.

Validation: four regression tests failed before implementation. The follow-up
review added positive and negative cases for strip tabs versus splits, invalid
remembered sessions, stale directory results, failed/cancelled closes, files in
place of directories, and broken/restored symlinks. The parent-replaced-by-file
case failed and exposed a missing `NotADirectory` check, which is now fixed.
Fourteen new regressions now pass. `cargo test --workspace --all-features --locked`
passed 1,018 tests (3 ignored). Workspace build, strict all-target/all-feature Clippy,
formatting, and diff checks passed. `cargo xtask integration` passed the real-PTY
suite, including worktree deletion refusal and explicit folder restoration.
`cargo xtask gui focus-editor-close --output /private/tmp/terminator-folder-review-native`
passed on macOS/Metal, including a three-tab far-left file-open/close case;
the fixture must observe a running file editor before closing it, so an open
no-op cannot pass. The captured image shows Terminal 1 selected after close.
It also changes a real shell's directory, reports its new cwd through the hook,
opens a GUI tab, and verifies the new session starts at the project root.
`cargo xtask gui file-close` also passed clean close, Cancel, Save and close,
Discard, and live-shell preservation. Both fixtures accept the daemon pruning
ended editor records. No installed app or live daemon was
replaced. Native Linux and Windows checks were not run.

CI already runs the unit suite on macOS, Linux, and Windows, and real-PTY
integration on macOS and Linux (`.github/workflows/ci.yaml`). These regressions
therefore run with the existing CI commands. The required `native-gui` CI job now
runs `focus-editor-close` and `file-close` on macOS and Linux before release builds.
Linux uses Xvfb, D-Bus, Openbox, and software OpenGL; both platforms select Glow
explicitly and install pinned Neovim 0.11.6. The fixtures run serially, and both
are attempted after a successful build even when the first fails. Logs and
screenshots are uploaded on success or failure. The release workflow already
requires the reusable CI workflow to pass before building release packages.
Both CI-wrapper commands passed locally on macOS with Glow (local Neovim 0.12.5).
Shell syntax, ShellCheck, and actionlint validation of the new job passed; release
dependencies were checked for all three package targets. Linux wrapper argument
forwarding, log capture, invalid-case rejection, and nonzero exit propagation were
checked with stub commands. Full Linux desktop execution and hosted execution of
the new CI job, including its pinned Neovim version, are not yet verified.

## Floating-window docks + shared font-atlas limit (2026-10-08)

Floating windows now own a `DockState<Tab>` rendered by the normal dock
renderer (splits, tab bars, caption `+`/split controls all land in the
issuing window; async creation completes into the originating window via
`After::Float` even after focus/project changes, with project-dock fallback;
OS-window close adopts split layouts whole and lone panes home; emptied
windows go away; editor closes name the window pane with the same
exact-or-nothing delayed-`:wq` rule as the main dock). The parent-only
4096 font-atlas cap is removed: eframe 0.36.1 builds immediate-viewport input
without calling the app's `raw_input_hook` (`epi_integration.rs:362` is the
only hook call site, on the root path), so the cap alternated the shared
atlas between 4096 and the renderer limit every frame (`Context::begin_pass`
stores each viewport's own input before `update_fonts_mut`;
`Fonts::begin_pass` recreates the atlas and drops the galley cache on any
`TextOptions` change). Every viewport now uses the renderer limit
consistently; the cap had no recorded incident behind it.

Eight new `nav_07` regressions (whole-layout dock-back preserving splits,
`FloatCreated` routing + fallback, in-window native splits, issuing-copy
closes, stale delayed-`:wq` no-op, emptied-window drop, `go_session`
no-duplicate) plus the updated hook test, each mutation-checked against its
fix (strict guard off, `insert_float` forced miss, dock-back forced
single-pane, vendor hook call removed — the test fails, then passes
restored). Full workspace suite green, strict Clippy and `cargo fmt --check`
clean, live Rust Analyzer diagnostics green. NOT run here (no desktop):
`cargo xtask gui float-window` — the existing `float-home`/`float-missing`
scenarios exercise the new single-pane float and dock-back paths and should
run in CI; a float-split click scenario needs multi-viewport fixture support
(the action player injects into root-viewport input only), so `float.rs` is
deliberately unchanged. No captures were produced in this environment.

## In-split tabs, in-dock detach/dock-back, float windows (2026-10-08)

Opening a tab inside a split stacks it in that leaf (`leaf-tab:*` records, leaf
`+` appends, `Open in current split` file action routes opens to the active
leaf instead of a new top-level tab). In-dock detach moves a pane to a new tab
and `Move to tab` re-homes it via existing move primitives, without a layout
version bump. `Float window` moves a terminal/file pane to a standalone OS
window; closing it docks the pane back, and quit docks all floats first, so no
pane is lost.

`cargo xtask gui float-window` passed 7/7 scenarios: `float-home`,
`float-missing`, `insplit`, `stacked-plus`, `stacked-switch`, `detach-dockback`,
`drag-detach`. OS window-listing confirms the float appears with its pane
title while the docked pane record disappears, and docks back on close with
the daemon sessions intact. Float content pixels are best-effort in the
standard background layout (the occluded float is denied Metal drawables, so
captures there stay annotated `(unpainted: no pixels captured)`); raising the
float above the fixture main window produced a clean painted capture — window
title, caption bar, prompt and cursor all crisp — proving the viewport renders
correctly. A floated backend used to be dropped by the end-of-frame prune and
re-attached every frame, stuttering both windows; floated terminals, images,
and markdown previews now seed the visibility sets first
(`floated_panes_seed_visibility_before_prune`). Unit suite 580 passed, strict
Clippy and `cargo fmt --check` clean. Captures and logs are in
`target/validation/native/float-window/*`.

## Terminal file-menu input and dismissal (2026-10-07)

An open terminal hover menu keeps its first file target until it closes. Mouse
and keyboard input are blocked for terminal panes, including the IDE strip,
through the closing frame so a menu click cannot change terminal selection.
The rest of the GUI remains usable. X, Escape and clicking outside dismiss the
menu. A dismissed target stays suppressed until the pointer leaves that file.
Menus for hidden or detached terminal panes are cleared.

Nine focused hover tests passed. The native `cargo xtask gui hover-menu` fixture
passed five cases: pointer movement over the adjacent file, Escape with the
pointer held on the original file, X, an outside click, and Open file. The last
case verified that the original file opened and the adjacent file did not; the
same shell PID remained alive throughout. Captures and logs are in
`target/validation/terminal-hover-menu/hover-menu`; the open-menu capture was
inspected. Strict Clippy, formatting and whitespace checks passed. The native
run used a release build with Wgpu and isolated fixture data. No live session
or installed application was changed.

## Wgpu default on all platforms (2026-10-07)

The app now enables `wgpu` as a default Cargo feature on every platform. Normal
builds select Wgpu. `TERMINATOR_RENDERER=glow` selects the compiled Glow fallback;
`cargo build -p terminator --no-default-features` builds a GUI that uses Glow
without Wgpu. The macOS-only dependency override was removed.

Three renderer-selection tests passed with default features, and three passed
with `--no-default-features`. The release workspace binary build passed with the
lockfile. Cargo feature graphs for Linux x86-64, Linux ARM64 and Windows x86-64
all include eframe's Wgpu feature by default. Linux and Windows native runtime
checks remain unrun; the earlier macOS native evidence below still applies.
Focused strict Clippy, formatting and whitespace checks passed.
The installed app and running daemon were not replaced.

## macOS Wgpu default (2026-10-07)

The first rollout enabled Wgpu by default on macOS, with
`TERMINATOR_RENDERER=glow` for recovery. Invalid overrides failed before data
setup or daemon startup. At that stage, Linux and Windows kept Glow unless
`terminator/wgpu` was enabled; their native runtime checks were not run.

Three renderer-selection tests passed, including the macOS default without the
`wgpu` feature, explicit Glow recovery, and invalid-override rejection. The
Release workspace builds with and without test-support passed, as did focused
strict Clippy checks with test-support. The ordinary build retains the existing
unused `rect` warning in `workspace_ui.rs`; that unrelated source was not changed.
The six-session native terminal smoke fixture also passed with default Wgpu,
including GUI reopen and preserved session identities.
Native Wgpu browser checks passed twice after an initial capture timeout. They
covered local HTML navigation, persisted targets, browser close and Open as text.
Glow passed the same browser fixture. Wgpu image checks passed for raster, SVG,
GUI reopen, corrupt-image handling, close and Open as text. Native captures and
logs are under `target/validation/wgpu-default-browser/browser` and
`target/validation/wgpu-default/images`.

The window-controls fixture passed header drag, edge resize, maximize/restore,
minimize/restore and both picker steps with each renderer. Its final native
close-button Accessibility action failed with `Native button action failed` for
both Wgpu and Glow; the full fixture is not a pass. The cause was not diagnosed.
Logs are in `target/validation/wgpu-default/window-controls/window.log` and
`target/validation/glow-window-control/window-controls/window.log`.
Actual system sleep recovery was not tested because it would suspend this Mac.
The installed GUI and its live daemon were not replaced or stopped.

## Wgpu feature and native comparison (2026-10-07)

At measurement time, `terminator/wgpu` selected Wgpu and Glow was the default.
Both release builds passed three idle and three output trials with six visible
terminal panes, isolated data, five-second warmup and 15-second measurement.
On this Apple M5 Max, median output GUI CPU was 12.15% with Glow and 9.32% with
Wgpu/Metal (23.3% lower); median peak GUI RSS was 211.78 and 218.69 MiB.
Idle CPU was 2.24% and 2.13%. One CPU core is 100%.
The first covered-window Wgpu capture timed out; those preliminary trials were
excluded and both renderers were measured again with visible, inactive windows.
Builds, focused strict Clippy, the CPU-time parser test, native captures,
formatting and whitespace checks passed. The installed app and live sessions
were not changed. GPU time, power, input delay and other platforms were not
measured. See [the comparison report](RENDERER-COMPARISON.md) for raw evidence,
method, order limits and repeat commands.

## Windows installer and update checks (2026-10-06)

`cargo xtask package` writes `terminator-windows.zip` on Windows: same `terminator/` tree as the Linux tarball (three `.exe`s, README, radio, licenses, icon) via an in-tree deflated ZIP writer (`xtask::zip_writer`, no new dependencies; CRC-32 check value and an independent from-spec decoder verify the round trip). The release workflow builds `x86_64-pc-windows-msvc` on `windows-2025`, verifies the three non-empty exes plus README with bsdtar, and uploads `terminator-vVERSION-x86_64-pc-windows-msvc.zip` (drafts now carry five files plus SHA256SUMS). The daemon `build.rs` emits `libvscode_diff.dll` with MSVC flags on Windows, matching the Lua loader's existing `dll` branch.

Settings → Updates on Windows is a notify-only GitHub Releases poll (minute cadence plus **Check for Updates…**, worker thread over reqwest/tokio, persisted `automatic_update_checks` default-on setting): a newer `vMAJOR.MINOR.PATCH` tag offers the Windows zip download, release page as fallback. Development/isolated builds never touch the feed; nothing downloads or installs automatically.

`cargo test --workspace --all-features --locked`: green across two runs (one parallel flake in a pre-existing navigation test passed alone and on retry). `cargo fmt --check`, workspace clippy `-D warnings`, `async-boundary`, and `cargo deny` pass. Not yet run on real Windows iron: MSVC compile of the vendored CodeDiff C sources, the `windows-2025` CI job itself, and a GUI smoke of the zip install.

`cargo check --workspace --target x86_64-pc-windows-msvc` and workspace clippy `--all-targets --all-features -D warnings` for that target now pass from macOS via `sh scripts/check.sh windows-check` / `windows-clippy`: committed shims (`scripts/zig-cc-win.sh`, `scripts/zig-ar-msvc.sh`) point cc-rs at zig 0.14.x (`TERMINATOR_ZIG` when not on PATH; MinGW headers stand in, check-only, never linked). The bare `cargo check --workspace --target ...` without that env still fails on missing `windows.h` by design; real linking stays on windows-2025 CI. This caught and fixed real Windows-target bugs: `transport::into_owned_fd` returned unix-only `OwnedFd` (now a cfg-gated `OwnedHandle` via new `terminator-sys::socket_into_handle`, keeping `forbid(unsafe_code)` everywhere else), a stdout/stderr type mismatch plus three pedantic lints in the Windows `run_command`, a synchronous `NamedPipeClient::open` wrongly wrapped in `timeout_at` (now retries to the connect deadline), a missing `Desktop` driver gate for `window-controls`, and Unix-only test helpers/imports that never compiled for Windows (gated `#[cfg(unix)]`, stacked so unwrap-allow keeps working). New tests: updater result state machine (`finish()`: offer-once, Current, Failed) and a Windows-only socket-handle validity test. Full host suite: 857 passed, 0 failed.

No Windows 2025 host is acquirable from a macOS session without publish side effects: local Docker cannot run Windows containers (and the daemon is down), no hypervisor is installed, and the normal provisioning path — the release workflow's `workflow_dispatch` onto `windows-2025` — creates a `v<workspace-version>` git tag and builds a real release draft, so it was not dispatched unasked (the dirty tree would not be under test there anyway). Closest local proxy, all observed: a probe zip built by the repo's own `zip_writer` with the real entry shapes (three 60 KB exe-like blobs, README, icon, radio, licenses, empty file, empty dir) extracts byte-identical under four independent readers — the in-tree spec decoder, bsdtar 3.5.3 (`-tf`, `-xf` + `diff -r`, same libarchive family as the CI verify step), Info-ZIP `unzip -t`, and Python `zipfile` with CRC checks (dates read back valid `1980-01-01`, dirs stored, files deflated). `zip_writer` 2/2 and `windows_updates` 4/4 unit tests pass; the DLL needs no zip slot because `build.rs` embeds `libvscode_diff.dll` into the daemon via `include_bytes!`, matching the Lua loader's `ffi.os == "Windows"` → `"dll"` branch. Still requiring a real Windows GUI run: minute-poll timing, **Check for Updates…**, and the persisted toggle end to end.

## Windows port foundation (2026-10-06)

IPC now goes through `terminator-core::transport`: Unix sockets on Unix, TCP loopback with a port file on Windows (same socket paths, same auth-token framing). `signals`, `sys::session` (new process group, no console window), `sys::console` (size + raw mode via the Console API), foreground/process checks, exe-name helpers (`.exe` on Windows), and Neovim `--listen` over named pipes are ported; the daemon accept loop, shutdown clients, hook attach bridge, GUI control socket, and xtask harness build on the same abstraction. Unix-only live-process/shell fixtures are `cfg(unix)`-gated with Windows equivalents where cheap (`cmd`/`ping` liveness, `symlink_dir/file`).

`cargo test --workspace --all-features --locked`: 848 passed, 0 failed (3 ignored). `cargo fmt --all --check`, workspace clippy `-D warnings`, `async-boundary`, and `cargo deny` pass. `cargo check --target x86_64-pc-windows-msvc` passes for `terminator-sys`, `terminator-updater`, and `terminator-native-edit` locally; `core`/`daemon`/`hook`/`git`/`app` need MSVC for their C deps (sqlite, aws-lc, CodeDiff) and are covered by the new `windows-2025` CI job instead. CI still runs real-PTY E2E on macOS/Linux only until the xtask fixtures learn ConPTY; no Windows installer or updater yet.

## IDE sidebar height (2026-10-03)

IDE mode can keep both sidebars full height, with the terminal strip only in the center column. The other position gives the strip the full window width and stops the sidebars above it. The status-bar columns button and the command palette flip `UiPreferences::ide_sidebars_full_height`. Missing preferences and named layouts stay full height. No daemon request and no layout version change.

`cargo test -p terminator --features test-support --offline --lib sidebar_height` passed: `ide_sidebar_height_defaults_full_and_round_trips`, `palette_toggles_ide_sidebar_height`, `status_sidebar_height_toggles_the_preference`, and `ide_sidebar_height_moves_the_terminal_strip`. `status_resources_do_not_overlap_terminal_toggle` still passes with the new button between the readout and the strip toggle.

## Agent wheel stuck (2026-10-03)

A wheel inside a full-screen agent could sit still. A missed mouse-up kept the selection drag, so later wheels scrolled local history and never reached the agent. macOS momentum-begin resets were dropping partial trackpad lines. An alternate screen with mode 1007 off and mouse reporting off was a local scroll of an empty grid. Cursor keys now cover that case. Wheel routing uses the live terminal mode. A wheel forwarded to the application returns a viewport parked in history to the live screen.

`cargo test --manifest-path vendor/egui_term/Cargo.toml --offline --lib` passed, including `trackpad_start_does_not_drop_a_partial_line`, `a_missed_mouse_up_does_not_keep_the_wheel`, `alternate_screen_wheel_reaches_the_app_without_mode_1007`, and `revealing_a_scrolled_view_returns_to_the_live_screen`. Live agent scrolling was not exercised.

## Selection scroll in agent terminals (2026-10-01)

The same failure happens off the alternate screen. A drag wheel that only
moved the viewport and pinned the selection to the stationary pointer left
the line entering at the far edge unselected, so the highlight did not grow.
Drag wheels now extend the selection by the lines the viewport actually
moved. Primary history, with or without mouse reporting, still scrolls
locally; at a history boundary, or with no scrollback, that offset change is
zero and the selection stays put. The alternate screen has no scrollback, so
that wheel is reported to the agent and the selection grows by the reported
count. A stationary pointer inside the pane does not `SelectUpdate` in the
same frame, which had put the extended end back on the pointer. Holding the
pointer outside the pane continues the scroll and pins the end to that edge.
An application clear during the drag does not drop the selection, and the
original press point stays the fixed end. An upward drag keeps its bottom
endpoint when the pointer moves again. A same-row right-to-left drag keeps
its press cell when the selection scrolls. A scroll immediately after an
application clear restores the previous range before extending it. Output
that scrolls the screen during a drag does not swap the fixed end, so the
next wheel and pointer move keep the press point.

`cargo test --manifest-path vendor/egui_term/Cargo.toml --offline --lib`: 85
passed. `cargo fmt --manifest-path vendor/egui_term/Cargo.toml -- --check`
passed. `drag_scroll_selects_the_history_line_that_enters_the_view`
checks that the revealed history row is in the selection and is the highlighted
top viewport row. `local_scroll_extends_by_the_lines_the_viewport_moved` checks
a five-line request against two lines of history, then a further request at
the boundary. `local_scroll_with_no_history_does_not_grow_the_selection` and
`stationary_drag_inside_the_pane_does_not_reset_the_selection` cover the two
clamped cases. `reviving_an_upward_drag_keeps_the_bottom_endpoint` clears an
upward drag and moves the pointer at the top again; the bottom line stays
selected. `backward_same_row_drag_keeps_the_press_cell_when_scrolling` and
`extend_after_clear_keeps_the_previous_selection` cover the same-row anchor
and the clear-then-scroll order. `output_during_drag_does_not_swap_fixed_endpoint`
scrolls the screen by two lines during a downward drag, then wheels and moves
the pointer; the original fixed end stays selected. Live nvim/agent dragging
was not exercised;
no daemon was
restarted.

## E2E regression fix, CI e2e/coverage jobs, and focused coverage (2026-09-29)

- `cargo xtask integration` failed deterministically at `regressions::history_burst`
  (`Expected every burst byte in saved history, got 0`). Root cause: the readiness
  markers (`BURST_READY`, `HISTORY_BURST_DONE`) appeared in the shell's echoed
  command line, so the wait returned before `stty -echo` or the 6 MiB pipeline ran,
  and `Stop` killed the shell first. The commands now assemble the token at runtime
  (`printf 'BURST%s\n' _READY`), so the wait observes real output. Full
  `cargo xtask integration` passes: `history_burst_bytes_saved: 6291456`.
- New real-daemon e2e case `integration::hook_controls` covers the user-invoked
  `terminator-hook ctl` surface headlessly: list, add-project, background create,
  stdin send, history read, worktree list, unknown-session refusal, and the 1 MiB
  input limit. Wired into `Task::Integration`; full `cargo xtask integration` passes.
- CI now runs the e2e suites and coverage. `.github/workflows/ci.yaml` gains an
  `e2e` job (macOS + Ubuntu) running `cargo xtask integration` and
  `cargo xtask idle-close`, plus a `coverage` job running
  `cargo llvm-cov --summary-only --fail-under-lines 50` and writing the table to
  the job summary. Two environment-dependent tests (sandboxed process-group SIGHUP
  and a socket reconnect) are skipped by name.
- Coverage baseline (`cargo test --workspace --all-features`): 59.8% lines / 62.1%
  functions overall; product crates excluding `xtask` fixtures 66.8% lines.
  Lowest product modules: `daemon` 44%, `hook` 50%, `sys` 32%, `updater` 26%;
  e2e-only modules read 0% under the cargo-test run because fixtures were excluded.
- New focused tests: `app::git_log` (real temp repository: log/refs/branch/blame and
  non-repository error), `player::ui` (panel render, clock, playlist time, EQ
  presets), `settings_ui` (every section paints, search narrowing), `dialogs_ui`
  (first-project chooser), and `terminator-sys` (`detach_session` process group,
  `double_fork_setsid` survival, `all_threads_waiting`).
- `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --all-features
  --locked -- -D warnings`, and `cargo test --workspace --all-features --locked
  --no-fail-fast` pass except two environment-dependent core tests
  (`signals::hangup_ends_a_spawned_process_group` and
  `generations::legacy_exit_recovery_requires_lock_and_preserves_original_records`),
  which need sandboxed process/socket access and reproduce on the clean tree.
- Not run: GitHub-hosted CI jobs, native `cargo xtask gui` fixtures (desktop), and
  the coverage job on Linux.

## Bounded notification waiters and 30 fps terminal repaints (2026-09-29)

- Daemon: `notifications::send` no longer spawns a thread per alert. One
  long-lived `desktop-notifications` worker serializes every wait, so at most
  one waiter exists. Every alert carries a submission generation; when a newer
  alert arrives the main thread removes **only that waiter's** delivered
  notification (matched by an invisible per-waiter marker) so the ObjC
  dismiss poll releases it and the worker presents the replacement right away.
  `removeAllDeliveredNotifications` is gone, so other Terminator
  notifications (GUI or other daemon generations) stay in Notification Center.
- A newer alert still replaces the waiting one immediately. An unanswered
  alert is removed after 10 s (`ALERT_WAIT`) so `wait_for_action` returns
  and the 0.5 s `deliveredNotifications` poll stops. macOS ignores
  `Notification::timeout`. A click during those 10 s still focuses the
  session. The pump stays a 1 ms slice on a 100 ms `poll` timeout.
- `unanswered_alert_ends_the_waiter_after_ten_seconds` covers the deadline.
  `release_keeps_other_banners_when_the_marker_is_intact` and
  `release_falls_back_to_the_title_when_the_marker_was_stripped` cover which
  banner is removed.
- Daemon accept loop is event-driven: the main thread blocks in `poll` with no
  timeout while no notification waiter exists, and a socketpair wakes it when
  a waiter starts or ends, when a newer alert preempts the active one, or when
  a shutdown request arrives. The previous non-blocking `accept` + 10 ms sleep
  did ~100 wakeups/s even when idle. Isolated smoke: idle CPU 0.0–0.2%, a
  `Snapshot` request answered, and a `Shutdown` request exits the daemon.
- Regressions: `notification_waiters_are_bounded_and_coalesce` queues a burst
  behind a blocked presenter and asserts only one waiter is live, that a burst
  coalesces to the newest alert, and that waiters never exceed one.
  `newer_alert_supersedes_the_waiting_one` asserts a queued alert supersedes
  the waiting one, releases the earlier waiter, and still keeps one live
  waiter. `marker_is_hidden_and_unique_per_generation` covers the marker.
- GUI/vendor: `egui_term` uses a leading-edge 33 ms throttle: an echo after an
  idle period repaints at once (no added input latency) while a sustained
  burst stays capped near 30 fps. Only terminals painted in the current frame
  wake the UI; hidden terminals mark the grid dirty and skip the wake. The host
  clears `set_painted(false)` for every backend before the exit-screen early
  return and sets it when the terminal is drawn.
- `cargo test -p terminator-daemon --all-features --locked` passed (daemon;
  app not run because unrelated in-progress app work did not compile in this
  tree). Strict workspace Clippy and `cargo fmt --all --check` passed; the
  daemon binary links `objc2-foundation` and starts.
- Not run: before/after native `sample` of the rebuilt package, GUI smoke, or
  replacement of a running installed daemon/GUI.

## Snapshot caching, generation retention, and idle polling (2026-09-29)

- Symptom: the GUI held ~40% CPU. `sample` showed the `gui-catalog-0` worker
  burning ~16% of a core inside `generations::saved`, and the 100 ms poll in
  `gui_services::start_polling` re-read and JSON-decoded every retired
  generation's whole state (28 generations, ~9.9 MB) on every tick.
- `async_client::Client` now caches retired-generation states (immutable once
  retired) and compares the cheap `SnapshotHint` before rebuilding the
  aggregate, so an unchanged 100 ms poll does no disk read, decode, or clone.
  Concurrent pruning is tolerated by skipping an owner whose state load fails.
- `generations::saved` drops live-only `presence`/`recent_events` and caps
  settled notifications and stopped agents (`State::compact_history`). Live
  growth caps: notifications 10,000→512, events 8192→2048, agents 512.
- The active daemon prunes retired generations beyond `RETIRED_RETENTION` (4),
  never removing a generation whose saved state still records a live session.
- Daemon `notifications::pump` only services the Cocoa run loop while a
  notification awaits an action; the agent status spin interval is 100 ms.
- `cargo test --workspace --all-features --locked`, strict workspace Clippy, and
  `cargo fmt --all --check` passed.
- Not run: before/after native `sample` of the rebuilt package, GUI smoke, or
  replacement of the running installed GUI/daemon.


## Attachment failure retry limit (2026-09-29)

- Nonzero attachment-bridge exits consume the three-failure budget regardless of
  elapsed lifetime. Previously, an exit after one second reset that budget.
  Child status is tracked by backend ID so an old bridge cannot affect its replacement.
- Read-only local inspection found the old `my-ai / terra form` owner socket and
  helper present but its runtime `auth` file absent. The installed GUI was 0.53.0;
  this checkout was 0.58.0. No live session or authentication files were changed.
- `cargo test -p terminator --lib retry_budget --locked --offline`: four passed,
  including repeated slow failed attachments. Formatting passed.
- Native flicker reproduction, package installation, and live recovery were not run.

## Presentation cache and bounded status spin (2026-09-29)

- Row lookup uses one index over sessions, presence, generations, hooks, and notifications. Unchanged sessions keep their `Arc`. Accepted snapshots reconcile once. `Go` does not invalidate. Replacing those collections refreshes a warm cache on the next lookup; in-place notice edits still reconcile explicitly. Tooltip age is computed at hover from `observed_at`.
- A visible running status asks for another frame after 33 ms. A clipped icon or a minimized window does not. Rotation follows elapsed time.
- `cargo test -p terminator --lib --offline --all-features`: 438 passed, 3 ignored.
- `cargo clippy -p terminator -p terminator-core --all-targets --all-features --offline -- -D warnings` passed. `cargo fmt --all --check` passed.
- Not run: before/after `sample`, native GUI smoke, optimized-build CPU/GPU comparison, sidebar virtualization, catalog caching, package install, or replacing the running GUI/daemon.

## Grok decoder and inspector expiry follow-up (2026-09-28)

- Enabled egui_extras' image loader for the bundled Grok PNG; the existing image
  dependency already enables PNG. A regression loads the actual asset through
  the application's installed loaders and waits for a nonempty texture.
- Snapshot handling expires verified observations older than five seconds before
  comparing revision hints, independently of the inspector thread. A deterministic
  test verifies the five-second boundary, a single revision bump while stalled,
  unchanged replies after expiry, and recovery on the next successful inspection.
  The GUI cache test also rejects an unavailable observation despite fresh IPC.
- 16 focused tests passed: icon decoding (1), presence presentation/cache (9),
  All-live egui rendering (1), and daemon presence (5, including two real-process
  fixtures). Strict workspace Clippy with all targets/features, formatting, and
  diff whitespace checks passed.
- Removed the duplicate presentation lookup and split the project-group chain.
  Optional cache refactors remain deferred; no 50-session profiling, native GUI
  run, live inspector fault injection, or running-daemon replacement was done.

## Agent visibility review fixes (2026-09-28)

- 33 focused app tests passed with all features: shared presentation/cache (9),
  attention navigation (2), unread ordering/counts (3), All-live and workspace-tab
  rendering (2), project sidebar sorting (1), and preferences (16).
- Four daemon presence tests passed, including two real-process fixtures and a
  regression proving unchanged inspections refresh hook timestamps without
  incrementing revision; agent appearance, foreground changes, unavailable
  inspection, and removal increment revision.
- Cache regression covers reuse across time, successful unchanged-snapshot
  freshness, loss/recovery of snapshot freshness, snooze expiry, and ended-session
  exclusion. Navigation follows the active terminal even after manual selection;
  marking the newest unread row read preserves its position.
- `cargo clippy --workspace --all-targets --all-features --locked -- -D warnings`,
  `cargo fmt --all --check`, and `git diff --check` passed.
- Native desktop interaction, live daemon upgrade, real PTYs, and performance
  profiling were not run for this follow-up. Render tests use the egui fixture;
  the daemon process fixtures launch test sleepers, not paid agents. No live
  sessions, installed hooks, or user configuration changed.
- Removed the stale untracked `PLAN.md`; preserved the pre-existing 0.52.0 version
  changes without committing them.

## Agent identity and live visibility (2026-09-28)

- Shared catalog (`crates/core/src/agents.rs`): 11 unit tests passed —
  six exact-executable matchers, `-bin`/Node/Bun wrappers, false-positive
  arguments/titles/paths, child-tool retention with nested-agent ignore,
  sibling entries, foreground preference, PID reuse, exit removal, zombie
  exclusion, five-second staleness, generic fallback.
- Hook/compat core regressions: 7 passed — verified-only process linking
  (wrong PID/start/kind/stale rejected, delivery preserved), identity-less
  delivery, no invocation inheritance, observations emit no lifecycle, old
  JSON parses, restart/prune clearing. Generations compat: 3 passed —
  merge gate matrix, `clear_owned`/`saved` stripping, socket-free mixed
  snapshot excluding historical and unavailable-owner presence.
- Daemon: 2 real-process fixtures passed (renamed test-binary sleepers as
  fake `codex`/`claude`/`pi` executables; appearance, sibling entries,
  removal-as-verified-empty) plus persistence-exclusion round trip. A
  copied `/bin/sleep` is SIGKILLed by macOS signing enforcement, hence the
  sleeper design. No paid agents launched.
- App: 8 presentation unit tests passed (brand/status pairing, no Working
  or Idle without hooks, unverified hook-only, multi-agent count,
  stale/unavailable, attention-count distinctions, live/unverified
  partition); 3 navigation/unread unit tests passed (waiting-then-failed
  oldest-first multi-project cycling with wrap, empty-queue info, retained
  unread selection with read-only lifecycle); 2 render tests passed
  (All-live grouping/search/filter with unverified section, workspace-tab
  aggregate badge). Palette label and width-reservation tests extended.
- `cargo fmt --all --check` clean.
  `cargo clippy --workspace --all-targets --all-features -- -D warnings`
  clean. `cargo check --workspace --locked` clean (one-line `Cargo.lock`
  edge for the daemon's direct sysinfo dependency).
- Full `cargo test --workspace --all-features --locked`: app 397 passed /
  13 failed, core 101/9, daemon 31/1, hook 6/7, all other crates green.
  Every failure reproduces identically on the clean tree (verified via
  stash comparison): sandbox-denied Unix-socket binds, loopback HTTP, and
  process/network fixtures. None in touched areas.
- Not exercised: live GUI run, native `gui` fixtures (desktop-gated),
  real agent CLIs, multi-daemon live upgrade, 50-session responsiveness,
  and live-PTY foreground end to end (sandbox denies `openpty`; foreground
  preference is unit-tested, and appearance/removal use real processes).
  No running daemon, installed hooks, database, or layout version changed.
- Follow-up: geometric placeholder glyphs replaced with official vendor
  marks (OpenAI monoblossom bundle, claude.com/pi.dev favicons, sst/opencode
  repo mark, xAI org avatar with transparency, Meta loop for Muse Code;
  Lucide bot/copy for generic/multiple). All seven SVGs rasterized with the
  vendored resvg 0.45.1 and visually verified on a dark contact sheet; the
  xAI PNG conversion verified flattened on dark. Full attribution in
  `crates/app/assets/icons/README.md`. App check/clippy/tests re-green.

## ntfy hook notifications (2026-09-27)

- Focused core regressions: 2 passed (default-off settings, validation and JSON
  round trip; duplicate/request/stale hook suppression).
- Focused daemon regressions: 2 passed (opt-in and payload privacy; curl JSON POST
  to a loopback HTTP fixture). The loopback test required execution outside the
  filesystem/network sandbox because localhost binding was denied there.
- `cargo check -p terminator --all-targets --locked --offline`, formatting and
  diff whitespace checks passed.
- Strict Clippy passed for core, daemon and app with all targets and features.
- Native Settings interaction, live agent/provider hooks and delivery to ntfy.sh
  or a phone were not exercised. No running daemon or installed hooks changed.


## Crash exiting the last strip terminal (2026-09-25)

- Crash log (`/tmp/terminator-ux/crashes/terminator-1790312992.log`)
  pinned `index out of bounds: the len is 0 but the index is 0` at
  `main.rs:3801` in `sync_active_session`. Root cause: removing the last
  tab empties the dock tree while `focused_node` goes stale, and the strip
  focus read indexed it blindly (`surface[node]`). Fix: checked
  `Tree::leaf(node)` reads in both the sync strip path and
  `Workspace::active_pane` (same latent hazard on main docks; the
  `find_active_focused` path was already safe).
- Unit: `sync_survives_an_emptied_strip_dock` (reproduced the exact panic
  location/message before the fix), `active_pane_is_none_for_an_emptied_dock`.
  Full app suite: 335 passed, 12 failed — the documented pre-existing
  sandbox socket/process failures, none in touched areas.

## Move one shell between the IDE strip and the main pane (2026-10-03)

- IDE mode stays on. Either direction: right-click "Move to main pane" /
  "Move to lower pane", `move_to_main` (`command+alt+M`) / `move_to_strip`
  (`command+alt+Down`), or the command palette. The menu queues the move
  while that dock is checked out and drains it after the dock is inserted.
  Menu to main opens the shell as its own workspace tab. Menu to the strip
  inserts it in the focused strip leaf and shows the strip.
- Drag matches other pane drags. A strip tab dragged out of the strip
  becomes a pane drag (egui_dock still owns the in-strip reorder) and lands
  on a main leaf, workspace tab, or tab gap. A main-pane caption dragged
  onto the strip moves that shell down. Editors stay. Releasing a strip drag
  back on the strip cancels. Entering IDE mode still pulls every main-pane
  shell back into the strip.
- Unit: `move_to_main_keeps_ide_mode_and_the_strip_sibling`,
  `move_to_strip_keeps_ide_mode_and_the_main_editor`,
  `queued_strip_move_waits_until_the_dock_is_checked_in`,
  `strip_drag_lands_on_the_main_leaf`,
  `strip_tab_drag_lands_in_the_main_pane`,
  `main_caption_drag_lands_in_the_strip`,
  `every_menu_action_has_a_unique_default_chord`, `palette_labels_are_stable`.
  The two drag tests need `--features test-support`.
  `cargo clippy -p terminator -p terminator-core --all-targets --locked -- -D warnings`
  clean. Full app suite and a live GUI were not run.

## IDE strip is a full terminal dock (2026-09-25)

- Splits from the strip landed in the main dock because creation anchored
  on the main dock only. Final design, per review: the strip hosts a
  second `DockArea` (own per-project `DockState` in `ui-preferences.json`,
  validated on load, null rects sanitized like main layouts) through the
  same `Viewer` with native tab bars, so tabs/splits/drag/menus behave
  identically to the main dock. Distinct area ids prevent cross-dock tab
  drags. Routing: splits follow the focused dock (`After::StripAt`),
  editors and new workspace tabs stay main; `go_session` reveals strip
  sessions in the strip; `remove_tab` prunes both docks. Focus: one global
  `active_session`, `sync_active_session` follows focus moves in both
  docks, `restore_cleared_focus` heals clears, toggle-off/collapse resync
  from the main dock. `ide_mode` stays session-only.
- Unit: `strip_docks_round_trip_and_default_empty`,
  `invalid_strip_docks_are_dropped_on_load`,
  `strip_creation_lands_in_the_strip_not_the_dock`,
  `strip_split_creation_splits_the_strip_leaf`,
  `splits_follow_the_focused_dock` (red before, green after),
  `go_session_reveals_strip_sessions_in_the_strip`,
  `sync_follows_dock_focus_moves_but_keeps_strip_clicks`,
  `cleared_focus_returns_to_the_strip_then_the_dock`,
  `toggle_off_resyncs_strip_owned_focus_from_the_dock`,
  `remove_tab_drops_strip_membership`. `cargo fmt --all --check` and
  workspace `clippy --all-targets --all-features` clean. Full app suite:
  333 passed, 12 failed — the documented pre-existing sandbox
  socket/process failures, none in touched areas.

## IDE mode toggle (2026-09-24)

- `toggle_ide_mode` (`command+E`, header IDE switch, palette) flips
  `UiPreferences::ide_mode`, pins both sidebars visible without touching
  saved widths/tool, and shows a resizable bottom terminal strip bound to
  the active live shell (first live shell fallback, placeholder otherwise).
  Status bar gains a compact player row (icon, position stamp, play/pause,
  next; hidden unless audio is active) and a persistent notification bell
  that opens the Agents inbox. No new daemon requests, no layout migration.
- Unit: `ide_mode_defaults_off_and_round_trips`,
  `toggle_ide_mode_pins_sidebars_and_preserves_widths`,
  `ide_terminal_session_prefers_the_active_shell`,
  `ide_terminal_strip_renders_without_sessions`,
  `ide_status_badge_renders_without_sidebars`, palette label assert;
  existing `every_menu_action_has_a_unique_default_chord` covers the new
  chord. `cargo fmt --all --check` and workspace
  `clippy --all-targets --all-features -- -D warnings` clean.
- Pre-existing failures unchanged on the clean tree (sandbox
  `Operation not permitted` on sockets/processes; verified via stash):
  app 12, core 9, hook `shutdown` 13 across binaries.

## In-terminal find + history filter + native-edit core (2026-09-20)

- `Cmd/Ctrl+F` (`find_in_terminal`, rebindable) opens a find bar over the live
  terminal: literal match, Aa case toggle, `n/m` count (`+` when capped at
  1000), Enter/Shift+Enter, Esc. Search covers live grid plus retained
  scrollback, never writes to the PTY, no-op in alt-screen mode. Saved-history
  viewer gains a case-insensitive filter box plus back button.
- New `terminator-native-edit` crate: char-indexed `Doc` buffer with
  coalescing undo/redo, minimal vim engine (Normal/Insert/Visual/V-LINE/
  Command, `hjkl w b e 0 $ ^ G gg` with counts, `d c y`/`dd yy cc x p u`,
  `:w :q :q! :wq :x`, `cw`-as-`ce`), egui source view, Markdown block model.
  Consumers program against `Buffer`/`ModalEngine` seams for the later
  `ropey`/`hjkl` swap. Session plumbing (daemon text flow) is the explicit
  next step; no protocol was changed.
- Unit: widget `find::tests` (6), `terminal_find_tests` (2),
  `history_filter_matches_case_insensitively`, native-edit (23: doc 7, vim
  11, blocks 5). `cargo fmt --all --check` and workspace
  `clippy --all-targets --all-features -- -D warnings` clean.
- Pre-existing failures unchanged on the clean tree (sandbox sockets/timing):
  core `generations` 6, app 13, hook `shutdown` 7. New suites: widget 45/45,
  native-edit 23/23, daemon 22/22, integrations 9/9.

## Native editor mode wiring (2026-09-20)

- Settings → Editor mode gains Native editor (GUI-owned buffer, no PTY) with
  a Vim keybindings toggle (`native_vim`, default on). File opens route to
  `Tab::NativeEditor` (layout v7; 8+ rejected, old GUIs stay read-only).
- Native tabs load/save on the fs pool (1 MiB, UTF-8, regular files), refuse
  to overwrite disk changes unless forced, disable Reload while dirty,
  follow the disk when clean, and block dirty close behind Save and
  close / Discard / Cancel. `:w`/`:q`/`:q!` honored; dirty tabs show ●.
- Unit: layout v7 round-trip, `terminal_find_tests` (2),
  `history_filter_matches_case_insensitively`, native-edit 23/23.
- Workspace `clippy -D warnings` is green except two spots outside this
  change: pre-existing dead sidebar helpers (dead at HEAD) and a
  collapsible-if in concurrent uncommitted daemon work.
- Review pass fixed: `:` unreachable (egui `Key::Colon` bypassed the
  name-based map), shifted digits arriving as counts (`$`→`4`), shared
  scroll ID across native tabs, Space-as-`l`, plus close guards for the
  data-level paths that bypass the dock hook (workspace close aborts with
  prompt, quit holds behind the prompt, orphaned buffers pruned).

## Workspace tab context actions (2026-09-17)

- Top-level tab menu: close all to the left/right (queued through existing
  `close_workspace` idle/editor/keep-running prompts; Cancel aborts the rest)
  and add tab to the left/right (same create as `+`, inserted at index).
- Unit: `add_at_inserts_between_existing_tabs_and_clamps`,
  `workspace_created_inserts_at_requested_index`,
  `add_tab_to_the_left_records_insert_index`,
  `close_tabs_to_the_left_queues_then_cancel_keeps_the_rest`,
  `empty_workspace_tabs_drain_without_prompt`,
  `unsaved_close_cancel_aborts_remaining_workspace_tabs`.
- Native `workspace-tabs` fixture not re-run; menu hits are unit-covered.

## Catalog-active owner marked Retired (2026-09-16)

- Symptom: Create (new tab/split) wrapped as `Archived` → `Operation requires a live session owner`. Prune toasted `Retired owner still has live records`.
- Unit: `restore_serving_repairs_catalog_active_marked_retired`, `create_reaches_catalog_active_owner_marked_retired`, `historical_owner_requests_stay_archived`, `snapshot_contacts_catalog_active_owner_marked_retired`, `recover_exited_does_not_retire_a_listening_catalog_active_owner`.

## OS webview browser tabs (2026-09-16)

- Decision: GUI-owned `Tab::Browser` (layout v6) via wry WKWebView/WebKitGTK. Dies with the GUI. v4 `Html` migrates. Isolated `webview/` profile. Local HTML + http(s). Covered panes hide the native view. Downloads denied. `window.open` http(s) opens another Browser tab. Wayland fail closed.
- Unit: layout migrate, v7 reject, player-only stays v5, html/http allowlist, relative file href reject, profile dir, eviction order, URL submit replaces tab, open keeps originating project, no editor PTY. `cargo clippy --workspace --all-targets --all-features --locked -- -D warnings` passed.
- Linux CI/release/`linux-check` install `libwebkit2gtk-4.1-dev` so `glib-sys` can find `glib-2.0`.
- OSV ignores `RUSTSEC-2024-0429` (`glib` 0.18 via wry/gtk3; unsound, no CVE; 0.20 blocked on wry) and `RUSTSEC-2024-0370` (`proc-macro-error` via gtk3-macros; unmaintained). Synced in `osv-scanner.toml`, `deny.toml`, `.cargo/audit.toml`.
- Blitz raster, worker, and `html_preview` removed. URL bar Go/Enter navigates http(s) in-place.
- `cargo xtask gui browser` passed: open JS `page.html` (layout v6, no extra PTY), close tab, Open as text (editor session). PNG capture does not include OS webview pixels (child NSView).

## Winamp-style full Player (2026-09-16)

- Full Player is one floating Winamp-style window (not a tab). Leftover `Tab::Player` panes are stripped without stopping playback. Classic 275×2 stacked chrome (main/EQ/playlist).
- Shuffle remaining-bag + repeat wrap covered by unit tests. Playlist ADD/REM/SEL/MISC/LIST stacks; radio via ADD url / Stations.
- `cargo test --package terminator --all-features --offline --locked`: 271 passed, 1 ignored.
- `cargo clippy --package terminator --all-targets --all-features --offline --locked -- -D warnings` passed.

## Explorer defaults and chrome player (2026-09-16)

- Explorer git-dirty HTML opens the Browser tab, not a diff. Git sidebar click opens a native diff and reuses the existing tab. Audio open plays without creating `Tab::Player`. Radio next wraps bundled stations. Closing a leftover Player tab does not stop playback.
- Chrome player icon paints left of the project-sidebar Agents bell; the icon opens a global Player view in the main pane, not a tab.
- `cargo test --package terminator --all-features --offline --locked`: 268 passed, 1 ignored.
- `cargo clippy --package terminator --all-targets --all-features --offline --locked -- -D warnings` passed.
- Native `git-open` now expects a Diff tab; not re-run on a desktop in this change.

## Notification sound and GUI player (2026-09-16)

- `cargo test --package terminator-core --package terminator-daemon notification_sound` / `os_banner_sound`: passed.
- `cargo test --package terminator --offline`: 217 passed (includes layout v5 player tab, audio open without Neovim, stream URL rejection, wav decoder).
- `cargo clippy --package terminator --package terminator-core --package terminator-daemon --all-targets -- -D warnings`: passed.
- Live OS banner sound and Icecast playback need a desktop audio device; not established by the unit suite.

## Dependency security workflows (2026-09-16)

Added Dependabot (Cargo only), Renovate (`github-actions` only), `deny.toml`,
`.cargo/audit.toml`, `.github/workflows/security.yaml`, and
`.github/workflows/scorecard.yaml`. README badges link CI, Security, MIT,
Dependabot, and OpenSSF Scorecard.

- `cargo audit` on this tree: 0 vulnerabilities, 5 unmaintained warnings (not
  treated as CI failures).
- License allowlist in `deny.toml` was taken from `cargo metadata --locked`
  SPDX strings. `cargo-husky` has no crates.io license field and is clarified
  as MIT (dev-only hook installer).
- OWASP Dependency-Check is `continue-on-error: true` because CPE matching is
  noisy on Cargo; flip to blocking after a suppression baseline exists.
  The job skips when `NVD_API_KEY` is unset (OWASP 13 fails NVD updates on an
  empty key). When set, NVD data is cached under `owasp-data/`.
- Snyk and Socket skip when `SNYK_TOKEN` / `SOCKET_SECURITY_API_KEY` are unset.
- OSV-Scanner uses `osv-scanner.toml` with the same unmaintained/unsound RUSTSEC
  ignores as `deny.toml` / `.cargo/audit.toml`.
- Hosted Security/Scorecard runs, secret-backed Snyk/Socket scans, Renovate App
  onboarding, and Dependabot alert enablement were not executed in this change.
  Scorecard badge 404s until the first `publish_results` run succeeds.

## Explicit session restart warning (2026-09-16)

The restart confirmation uses bold danger-colored text for session termination
and unsaved editor loss, with a “Stop all sessions and restart” button.

- Workspace formatting and test-support build passed.
- `cargo xtask gui installation --output /tmp/terminator-restart-warning-preview`
  passed using disposable sessions, including cancellation and restart/relaunch.
- Inspected native capture: `/tmp/terminator-restart-warning-preview/installation/restart-confirm.png`.
  No user sessions were restarted.

## Keyboard protocol and updater review fixes (2026-09-16)

Modified navigation keys and F1–F12 now use the kitty protocol's CSI letter/tilde
encodings; F13–F35 retain CSI u. macOS updater helpers are compiled only on macOS
or in tests, avoiding unused-code warnings in the Linux application target.

- `cargo test -p egui_term --locked --offline keyboard::tests`: 7 passed,
  including navigation keys, F1–F12, and F13/F35 boundaries.
- `cargo test -p terminator --locked --offline updater::`: 6 passed.
- Workspace Clippy with all targets/features and `-D warnings`, workspace
  formatting, and explicit formatting of the vendored keyboard module passed.
- Checks ran on macOS; Linux compilation and native Neovim input were not run.

## Unbound Command/Ctrl terminal chords (2026-09-16)

Unbound Command/Ctrl keys are forwarded as kitty CSI u (Cmd+E → `CSI 101;9 u`).
Ctrl+E stays ENQ. Copy chords are not forwarded. Settings `command+T` still
consumes and removes the key event so it is not also typed.

- Unit: `egui_term` keyboard encoding; app shortcut consumption.
- Native desktop typing of Cmd+E into a live Neovim mapping was not recaptured
  in this change.

## Stable latest-activity sidebar (2026-09-15)

Selecting a visible project no longer stamps `project_activity`. Latest activity
ranks session, agent, and notice times, plus restore/add/worktree. Click, palette,
go-session, and hide-next keep order.

- Unit tests: visible select/go-session keep rank; restore/add/worktree move to
  top; hide-next does not bump the remaining project.
- `cargo test --workspace --all-features --locked` passed. Clippy `-D warnings`
  and rustfmt passed.
- `cargo xtask gui project-sidebar` passed. Latest-activity capture clicks the
  non-top project and still waits for activity order (first project remains first
  from its later editor session), including after GUI restart.

## HTML Blitz preview (2026-09-15)

- Decision: no Chromium/CEF/webview. Local `.html`/`.htm`/`.xhtml` open as
  GUI-only `Tab::Html` rastered by Blitz CPU (`anyrender_vello_cpu`). Header
  always has Open in browser (`file://` / `Job::Browser`), plus Reload and
  Open as text. Fail closed with an error label; never a blank tab.
- DummyNet: no JS, no HTTP. Layout v4. Transitive `stylo` is MPL-2.0.
- Unit: extension gate, 2 MiB oversize, inline HTML raster, open creates no
  editor session. Native GUI screenshot was not recaptured in this change.

## Review regressions (2026-09-15)

- `cargo test --workspace --all-features --locked`: 233 passed with local
  socket/process access and the parent terminal environment intact.
  Workspace Clippy with `-D warnings`, rustfmt, and `git diff --check` passed.
- Native diff rows reserve missing split cells and clip each side. Document-wide
  cached widths retain horizontal scroll range when long lines leave the visible
  rows; refreshed documents invalidate the cache. Unified/Split keep independent
  scroll positions. Split rows now use the same font height as virtualization.
- Headless egui regressions cover insertion/deletion-only rows, long lines on both
  sides, the rightmost text, vertical plus horizontal scrolling, mode switching,
  width-cache invalidation, and split row pitch. These inspect layout/paint output;
  no new native desktop screenshot was captured.
- Shutdown socket tests run in isolated child test processes with
  `TERMINATOR_SESSION_ID` removed, without changing the production refusal to
  shut down from inside a managed session or mutating parallel tests' environment.
- `cargo xtask idle-close` passed for zsh, bash, unsupported sh, and the zsh
  prompt-framework case. Fish was unavailable. The new command-submission case
  uses an ordered attachment resize to acknowledge PTY input forwarding, then
  immediately requests idle close without a command-settling sleep and verifies
  that the shell remains alive. It does not prove ordering across unrelated
  sockets before the daemon receives their input.


## Native diff gutter chrome (2026-09-15)

Unified/split paint no longer stuffs `{:>4} {:>4} ±` into the same galley as
code or inherits the app's 8px `item_spacing`. Rows use the monospace line
height, stay left-aligned, and number/`+/-` columns are pixel-measured.

- `workspace_ui::tests`: short vs long equal lines share code x; delete/insert
  signs sit right of their numbers; split paints old on the left and new on the
  right; consecutive row pitch is font height (12–22px), not height+8.
- `cargo test --locked --features test-support --bin terminator workspace_ui::tests`
  and `diff::tests`: 11 passed. `cargo clippy --workspace --all-targets --all-features --locked -- -D warnings`
  and `cargo fmt --all --check` passed.
- Live native GUI screenshot of a real dirty file was not re-captured in this
  change; rebuild the GUI to see the chrome.

## Native Git diff viewer (2026-09-15)

Git reviews default to a GUI `Tab::Diff` built with similar (line and word hunks)
and syntect (syntax), computed on the existing jobs worker. Settings → Terminal
& Editor → Diff viewer can select Neovim CodeDiff when `nvim-review-v1` is
present. Explorer always opens the file's default viewer, including git-dirty rows.
Git sidebar click on a modified, untracked, or deleted file opens the diff
(working-tree side when that side is dirty, otherwise staged). Conflicts still
open the file. Context **Open file** uses the default viewer.

- Unit tests cover snapshot sides, word-level inserts, untracked/binary/outside
  paths, Native vs Neovim routing, and `Change::default_staged`.
- `cargo xtask gui reviews` sets `review_mode=neovim`. Native default is covered
  by `legacy-diff` (no `CreateReview`) plus routing unit tests.
- Live native GUI paint, delay-click timing, and a real Neovim-mode review were
  not re-run in this change; record that follow-up in a later entry.

Native diff paths reject
symlinks before resolving directory aliases, preserving the selected Git entry.

- Regressions cover Git click opening a native diff without duplicating the tab,
  explorer dirty HTML opening the browser, internal/external/dangling symlinks
  on both diff sides, and deletion through a repository directory alias.
- `env -u TERMINATOR_SESSION_ID cargo test --workspace --all-features --locked --quiet`:
  all 208 tests passed. The inherited session marker otherwise trips two hook
  fixtures' outside-Terminator guard; the successful run allowed isolated Unix
  fixture sockets and filesystem watches outside the sandbox.
- `cargo clippy --workspace --all-targets --all-features --locked -- -D warnings`,
  `cargo fmt --all --check`, and Git diff whitespace checks passed.
- Pointer regression coverage uses headless egui input; a live native GUI smoke
  test was not run for these fixes.

## Minimized GUI control and cleanup timeout (2026-09-14)

The running daemon remained healthy with both live shells intact while a read-only
GUI snapshot timed out after 5.05 seconds. A three-second process sample showed
the GUI in eframe's invisible/minimized-window path. Source inspection found IPC
response processing and exit checkpoints only in `App::ui`, which eframe skips
there. The earlier native cleanup test covered a visible window and missed this.

Extending the native fixture to minimize its disposable window reproduced the
unresponsive GUI status endpoint before the code change. Moving worker responses,
native exit handling, checkpoints and heartbeats to `App::logic` fixes the
dependency on rendering. Heartbeats remain suspended during exit. GUI requests
also carry a deadline and cannot perform late actions after expiring in the queue.

- All 155 workspace tests passed, including expired-request rejection without a
  late project/file action. Log: `/tmp/terminator-minimized-workspace-tests-final.log`.
- Workspace binaries/examples test-support build, strict workspace Clippy,
  formatting and whitespace checks passed.
- Native installation recovery passed with both visible and explicitly minimized
  GUIs. Each cleanup case used a shell and unsaved Neovim editor, verified normal
  GUI exit, retained on-disk file contents and ended records without relaunch.
  [Minimized cleanup result](screenshots/helper-recovery/cleanup-minimized.json).
  Captures/logs: `/tmp/terminator-minimized-close-final/`.
- Native GUI-update continuity also passed after moving checkpoint processing,
  including preserved sessions and unsaved editor state across GUI replacement.
  Artifacts: `/tmp/terminator-minimized-update-final/`.

No user sessions were stopped and the installed GUI was not replaced. Older
installed GUIs need their window restored and a complete normal quit before
retrying cleanup; the permanent minimized-window fix requires the rebuilt GUI.
The reproduction and native verification were on macOS; Linux native behavior
was not exercised in this follow-up.

## Version-mismatch restart (2026-09-15)

Detached `ctl shutdown --stop-all --relaunch` and in-app **Restart session service**
quit the GUI, stop live sessions without force-kill, drop `ui.lock`, and respawn
this installation with `TERMINATOR_DATA_DIR` / `TERMINATOR_RUNTIME_DIR`. Sparkle
Install and Relaunch is unchanged. Idle auto-repair is unchanged.

- Unit: session-leader `setsid`; missing exe / failed GUI close do not Stop;
  successful relaunch writes isolated env after lock release; stop timeout
  relaunches without `ShutdownIfIdle`; in-session still refused; GUI restart
  hidden for newer/idle daemons; confirm cancel does not enqueue a job; copied
  stop-all includes `--relaunch`.
- `cargo xtask integration`: two-session `--relaunch --exe stub`, history kept,
  ended records not revived, stubborn HUP keeps the daemon and still launches
  the stub. Large-snapshot fixture uses distinct invocation IDs so wait-supersede
  does not dismiss the 130-notice payload.
- `cargo xtask gui installation` passed. Evidence:
  `target/validation/native/installation/restart-cancel.png`,
  `restart-confirm.png`, `restart-relaunch.json`
  (`restarted`, `unsaved_buffer_not_written`, `history_not_restarted`,
  `helper_available`).

## Explicit stop-all cleanup (2026-09-14)

Added `terminator-hook ctl shutdown --stop-all` and a separate copyable command
under Installation → Stop all sessions and shut down. The command checkpoints and
closes the GUI, stops daemon-owned sessions, waits for their end, flushes history
through shutdown, and waits for socket removal and lock release. Saved records
remain. Unsaved buffers are explicitly discarded; refusal/timeouts are errors,
not force-kill fallbacks. The hook now reuses the workspace's existing fs2 package.

The first real-PTY run found that background worker Arcs could leave the private
helper directory behind on normal process exit. Teardown now removes that exact
directory explicitly while holding the daemon lock. No saved history is removed.

- All 154 workspace tests passed, including new failed-GUI-save and
  changed-generation/concurrent-session refusal tests. Shell quoting tests cover
  both displayed commands. Socket/watcher tests needed access outside the sandbox.
- Workspace binaries/examples build with test support, strict workspace Clippy,
  rustfmt and diff checks passed.
- `xtask integration` passed: default/self shutdown refusal, two-session cleanup,
  helper/socket teardown before return, retained history and ended records after
  restart, and an HUP-ignoring session that times out without retiring its daemon.
  The fixture then explicitly exits its stubborn shell. Existing integration
  regressions also passed. Log: `/tmp/terminator-stop-all-integration-final.log`.
- The extended native installation fixture passed. The cleanup command itself
  closed an isolated GUI normally, stopped a shell and an unsaved Neovim editor,
  preserved the on-disk file without silently saving its buffer, and retained
  historical records without relaunch. The existing manual/idle/reconnection
  cases passed, and the [stop-all explanation](screenshots/helper-recovery/stop-all-command.png)
  was visually inspected. Captures/logs: `/tmp/terminator-stop-all-ui/`.

The two observed live user sessions were not stopped. The installed app/helper
were not replaced; the new command is available from the locally built helper.
Linux native rendering and detached processes that escape terminal job control
were not exercised. Stop-all uses normal daemon termination and reports sessions
that refuse to exit; it is not an unconditional OS process-tree kill.

## Manual recovery instructions and reconnect banners (2026-09-14)

Settings → Updates → Installation now explains manual recovery for legacy
services and provides **Copy shutdown command** after live sessions finish.
The command uses the current GUI's absolute helper/data/runtime paths with shell
quoting. Instructions require fully quitting the GUI before running it in another
terminal, then reopening after shutdown. No legacy shutdown is executed by the UI.

Successful snapshots clear old connection errors while preserving unrelated
operation failures. Transport failures invalidate the worker's snapshot hint so
an unchanged daemon can restore connected status. GUI Ping/Snapshot requests now
observe the GUI directly without requiring or refreshing the daemon first;
presentation actions retain their daemon state refresh.

- All 152 workspace tests passed (101 app, 26 core, 15 daemon, 3 hook,
  4 integrations, 3 packaging), including shell metacharacters/custom endpoints
  and clearing connection errors without hiding failed operations. The initial
  full-workspace sandbox run blocked socket/watcher fixtures; rerunning with
  access to their isolated sockets and watchers passed.
- Workspace binaries/examples build with `terminator/test-support`, strict
  all-target/all-feature Clippy, formatting and whitespace checks passed.
- The extended native installation fixture passed: [manual instructions](screenshots/helper-recovery/manual-recovery.png),
  live-session protection, idle repair, and [automatic banner clearing](screenshots/helper-recovery/reconnected.png)
  after a temporary socket outage with identical daemon generation and revision.
  An initial outage test exposed the GUI status endpoint's daemon dependency;
  the final fixture verifies recovery without causing a state refresh itself.
  Captures are under `/tmp/terminator-manual-recovery-ui-verified/installation/`.
  Copyable shell text was executed only against a harmless argument-reporting
  fixture helper; native clipboard transfer was not exercised.

After the user's manual shutdown, a process check showed the original GUI still
open and no daemon. Starting the installed daemon restored version 0.16.0 with an
available private helper and no degraded warning. The inventory retained all
110 ended and 10 interrupted sessions, with no live sessions or historical
relaunch. The installed GUI was not replaced; its stale banner can be dismissed
or cleared by quitting and reopening now that the daemon is reachable. The UI
changes above are local builds, not an installed or published application update.

## Installed 0.16.0 helper and history diagnosis (2026-09-14)

A read-only process check and authenticated health snapshot confirmed the GUI
was running from `/Applications/Terminator.app`, while its older daemon still
referenced an `AppTranslocation` installation. That daemon reported no version,
neither `shutdown-if-idle-v1` nor `stable-helper-v1`, and the old queue-saturation
warning. Its inventory contained no live sessions at inspection. The disabled
repair action therefore reflected unsupported safe restart, not missing files
in the current installed app. Logout/login is one recovery option. Inspection of
the older daemon source also confirmed an existing manual `Shutdown` request
that rejects live sessions and flushes history. After saving work and quitting
the GUI to prevent new session creation, users can invoke the installed helper
with `rpc '"Shutdown"'`, wait for daemon exit, then reopen the installed app.
This legacy check is not serialized against concurrent creation and is therefore
not a substitute for the capability-gated automatic repair path. The manual
shutdown command was inspected, not executed against the user daemon.

Copies of the installed 0.16.0 build 15 daemon/helper passed the existing real-PTY
integration suite through `TERMINATOR_TEST_BIN_DIR`. The history regression saved
all 6,291,456 payload bytes without truncation; the helper regression preserved
the private executable and original shell after removing its source installation.
Logs and binary hashes are in `/tmp/terminator-installed-check-cel6zhj9/`.
Fixtures used temporary state and required local socket/PTY access outside the
sandbox. The installed application and user daemon were not changed or restarted;
post-recovery production health and native rendering were not tested. Previously
dropped history remains lost. No additional application-code change was needed.

## Release cache collision and build scheduling (2026-09-14)

Run [34851813492](https://github.com/aiman2039/terminator/actions/runs/34851813492)
at `10f9f39516875a3cf6eb6918e8ec4070501471aa` failed in universal assembly because
the compiler cache restored `target/package/Terminator.app`. The four native
builds succeeded concurrently; the Intel macOS job took 11m56s, including 8m03s
for packaging/building, 54s for cache restore and 1m58s for cache cleanup/save.

Native release builds now share a composite action across separate macOS/Linux
matrices. Assembly waits only for macOS and consumes the Apple Silicon job's
archived `xtask` executable. Packages and extracted slices stay under
`RUNNER_TEMP`; the old generated package directory is removed after cache restore
without removing compiler artifacts. Packaging builds only the three shipped
executables and their dependencies. Both tooling and application builds emit
Cargo HTML timing artifacts, including available reports after build failure.

Validation on Apple Silicon, macOS 26.6.2, Rust 1.97.1:

- All 150 workspace tests passed (99 app, 26 core, 15 daemon, 3 hook,
  4 integrations, 3 packaging). The packaging regressions preserve existing
  outputs, reject a dangling app symlink, and reject a restored empty app
  directory before reading assembly inputs. Existing socket/watcher tests needed
  execution outside the sandbox; their initial permission failures were not
  application regressions.
- Strict all-target/all-feature workspace Clippy, rustfmt, and diff checks passed.
- Actionlint 1.7.12 checked the release workflow and the composite steps through
  a synthetic workflow wrapper. YAML parsing and all 16 shell blocks passed
  `bash -n`. Dependency checks verified four native targets, no Linux dependency
  for macOS assembly, both platforms required for draft upload, and no Cargo or
  Rust-cache action in assembly.
- Executing the actual legacy-cache cleanup body in a disposable checkout
  removed only `target/package`, retaining a marker in `target/release/deps`.
- The first local release package build took 34.24s with existing dependency
  artifacts; this was not a cold build. After the final source edit, identical
  packaging commands took 2.80s then 1.91s. The latter rebuilt no crates:
  development and optimized Cargo phases finished in 0.09s and 0.16s respectively.
  The logs confirm that no optimized `xtask` was built. Strict deep ad-hoc signature
  verification of the resulting native app passed.
- The actual tooling archive/restore and assembly shell bodies were exercised
  using the freshly built ARM app, the successful Intel slice from the failed
  run (artifact `10351139933`), and Sparkle 2.10.0 with its pinned SHA-256 verified.
  The already verified SDK archive was copied locally instead of downloading it
  again. A dummy public update key was used; no private keys were involved.
  Assembly succeeded with an unrelated cached app directory still present and
  a `cargo` shim that fails on invocation. `lipo` verified both architectures in
  all three assembled executables. The archived tool retained its executable
  permission and passed its ad-hoc signature check after extraction.

Logs, assembly fixtures and local packages are under
`/tmp/terminator-ci-fix-validation/`; Cargo reports are in `target/cargo-timings/`.
These timings are local verification, not measured GitHub speedups. No workflow
was dispatched, cache deleted remotely, tag moved, release published, signing
credential used, or installed application changed. Hosted execution and final
Developer ID signing/notarization remain to be checked on the next release run.

## Private daemon helpers and installation recovery (2026-09-14)

Each new daemon now pins its bundled helper in private persistent app data before
serving requests. Shell hooks and supported GUI attachments use that copy.
Settings → Updates → Installation handles older/missing helpers with live-session
navigation and a checkpointed, capability-gated idle repair.

Local validation on Apple Silicon, macOS 26.6.2, Rust 1.97.1:

- Workspace build with binaries/examples and `terminator/test-support`, formatting,
  strict all-target/all-feature Clippy, and `git diff --check` passed.
- All 147 workspace tests passed (99 app, 26 core, 15 daemon, 3 hook, 4 integrations).
  Regressions cover independent helper copies, missing source/cleanup, GUI helper
  capability fallback, legacy errors without health metadata, duplicate repair,
  live/unsupported/newer-daemon protection, generation changes, refused concurrent
  shutdown, and an unresponsive daemon whose lock remains held.
- `cargo xtask integration` passed. The new real-PTY regression overwrote and
  removed the running daemon's entire source installation, executed the pinned
  helper inside the original shell, and created another terminal with the same
  daemon generation. Removing executable permission from the private copy then
  invalidated conditional health; missing-helper failure preserved live sessions.
  All existing transport, hook, history, worktree and idle-shutdown race checks passed.
- `cargo xtask gui installation --output /tmp/terminator-helper-recovery/final`
  passed. Native screenshots show [repair blocked by a live session](screenshots/helper-recovery/live-sessions-preserved.png)
  and [successful idle repair](screenshots/helper-recovery/repaired.png).
  The fixture verified a new healthy daemon, ended-session history without relaunch,
  and new terminal creation. [Result record](screenshots/helper-recovery/installation.json).
  Fixture executables are frozen before captures so another Cargo build cannot
  replace test-support binaries during the run.
- `cargo xtask gui updates --output /tmp/terminator-helper-recovery` passed,
  retaining the daemon/session identities, workspace layouts and an unsaved
  editor across GUI replacement, with continuing input/output and new sessions.
- A local development app was packaged at
  `/tmp/terminator-helper-recovery/package/Terminator.app`; strict deep ad-hoc
  code-signature verification passed. Package creation does not install it.

PTY/native fixtures required execution outside the sandbox to bind their isolated
Unix sockets. Production sessions, agent configurations, privacy grants and the
installed app were untouched. Linux native rendering, Developer ID notarization,
Gatekeeper and signed Sparkle installation were not exercised. Daemons too old to
advertise safe idle shutdown receive logout/login guidance after saving work and
closing sessions; they are never killed or sent unsupported requests.

## Universal macOS packaging and session-preserving GUI updates (2026-09-14)

Implemented universal assembly, the dynamically loaded Sparkle 2.10.0 controller,
Updates settings/native menu action, acknowledged asynchronous exit checkpoints,
and capability-gated retirement of older idle daemons. Production publication is
gated on signed-update validation; no release, signing secret, or production
installation was changed in this work.

Local evidence on Apple Silicon, macOS 26.6.2, Rust 1.97.1:

- Workspace build with binaries/examples and `terminator/test-support`, formatting,
  strict all-target/all-feature workspace Clippy and `git diff --check` passed.
- All 134 workspace unit tests passed (91 app, 24 core, 12 daemon, 3 hook,
  4 integrations). New regressions cover failed persistence, pending creation and
  pickers, follow-up draining, duplicate exit requests, timeouts, stale success
  replies, modeled installation cancellation/retry, unknown layouts and
  legacy/newer daemon preservation. Socket/PTY tests
  require execution outside the filesystem/network sandbox.
- `cargo xtask integration` passed, including eight simultaneous creation versus
  idle-shutdown races, existing real-PTY reconnect/same-PID checks, hook delivery,
  legacy-client behavior, daemon recovery without relaunch, worktree controls,
  oversized snapshots, stalled attachment cleanup and terminal-editor operands.
- `cargo xtask gui updates` passed with the pinned Sparkle framework loaded into
  an isolated fixture app. The fixture's explicit controller-availability check
  passed. It exercised window close and native Quit, replaced all three installed
  executable copies, and retained daemon generation/PID, four session IDs/PIDs,
  project/top-level-tab identities, split trees/fractions/focus (excluding derived
  screen rectangles), hidden-project state and Markdown mode. Output and input
  continued; an unsaved Neovim buffer remained unsaved on disk and modified in
  memory; new session creation and an event delivered through the replaced hook
  worked. Foundation preferences were redirected to a temporary fixture home.
- [Continuity inventory](screenshots/updates/continuity.json),
  [before replacement](screenshots/updates/before-replacement.png),
  [after replacement](screenshots/updates/after-replacement.png), and
  [Updates settings](screenshots/updates/settings.png) are retained. IDs, PIDs and
  temporary paths in this evidence identify the completed isolated run.
- Downloaded Sparkle 2.10.0 and verified its archive SHA-256 against the release
  asset digest. Universal assembly passed with small native C executable fixtures
  compiled for Intel and Apple Silicon, plus the actual pinned Sparkle framework;
  all bundled Mach-O files passed both-architecture checks and framework symlinks
  remained intact. This validates the assembly path, not a universal Rust release.
- Release workflow YAML parsed; all 12 shell blocks passed `bash -n` and embedded
  Python blocks compiled. Hosted GitHub jobs, the pinned CI Rust 1.95 toolchain,
  Intel-native GUI execution and Linux execution were not run here.

The native fixture exposed and fixed two AppKit integration failures: invoking
termination inside winit's active callback re-entered its event handler, while
`NSTerminateLater` blocked GUI checkpoint progress. The final bridge intercepts
`terminate:` without replacing winit's delegate, then invokes its original
implementation in a later main-queue callback. Both native exit paths passed
with this implementation.

Remaining rollout gates: two genuinely Developer-ID-signed and notarized versions
through Sparkle on **both Intel and Apple Silicon**, including Install and
Relaunch, installation on quit without reopening, Later/Skip, offline checks,
invalid feed/archive signatures, interrupted downloads, authorization or
installation cancellation, and read-only/translocated installs. The local fixture
uses an unreachable loopback feed and dummy public key and does not install via
Sparkle. Signing-key setup remains operator-owned. Keep
`SIGNED_UPDATE_VALIDATED` unset until that matrix passes; see
[UPDATES.md](UPDATES.md). Session continuity assumes the daemon survives; crashes
and reboots remain separate recovery cases.


## Clipboard image paste (2026-09-14)

- Reviewed Orca's [terminal clipboard routing](https://github.com/stablyai/orca/blob/main/src/renderer/src/components/terminal-pane/terminal-clipboard-paste.ts)
  and [temporary PNG writer](https://github.com/stablyai/orca/blob/main/src/main/window/clipboard-image-temp-file.ts):
  nonempty text takes priority; image-only clipboard contents become a temporary
  PNG whose path is pasted into the terminal. Terminator implements this locally
  using arboard and its existing image encoder, with shell-quoted paths.
- Cmd+V on macOS, Ctrl+Shift+V on Linux, and the terminal's Paste context menu
  support image-only clipboard contents. The egui-winit patch preserves empty
  text paste intent; the GUI routes image reads/encoding/writes to its worker.
  Results carry the originating session ID and never use the later active tab.
- PNGs use exclusive random filenames with Unix mode 0600 in the OS temp
  directory. Files survive GUI exit for daemon-owned agents; eventual cleanup
  is left to the OS. Invalid RGBA sizes and images above 128 MiB are rejected.
  Paths refer to this machine; no SSH upload is performed.
- All 81 app tests passed, including three clipboard regressions covering pixel
  round trips, unique/private retained files, quoted paths, malformed input, and
  one-time event consumption with text preservation. Locked all-target app
  checking, workspace strict Clippy, formatting, diff checks, and
  `cargo build --workspace --locked` passed.
- Native macOS follow-up passed using the real NSPasteboard, a normal GUI,
  Orca-generated Cmd+V, and two daemon-owned raw PTY receivers that record input
  without executing it. Image-only paste delivered exactly one quoted PNG path;
  text-only and mixed text/image paste delivered the expected text exactly once;
  an empty clipboard delivered nothing. Switching to the second project routed
  the next image only to its terminal. Each 32x24 PNG matched every decoded
  source pixel and had mode 0600; generated files survived GUI exit.
- The rendered context-menu Paste action passed through the existing native
  fixture mouse-event driver, using the real image clipboard and PTY receiver.
  Orca's OS right-click delivery could not be verified; this menu result is a
  GUI fixture result, distinct from the successful native OS keyboard tests.
- Evidence: `target/validation/clipboard-e2e/results.json`, `source.png`,
  `menu.png`, `menu.log`, and `REPORT.md`. Clipboard formats were retained in
  memory and restored; an earlier attempt preserved externally changed clipboard
  contents. Cleanup stopped only the isolated fixture GUI/daemon/sessions.
- Orca's focus check rejected the always-on-top screenshot fixture; the normal
  layer-0 GUI allowed native keyboard testing. No application fix was needed.
  Linux X11/Wayland runtime behavior, SSH upload, live-agent image recognition,
  and switching focus while image encoding is still in flight remain unverified.

## Project terminal indentation (2026-09-14)

- Expanded project terminals indent one standard spacing step beyond the actual
  project row, accounting for its separate expand/collapse button.
- Added and passed `expanded_project_terminals_stay_indented_at_all_sidebar_sizes`:
  measured parent/child row rectangles at widths 180, 280, and 420 points,
  scales 1 and 2, both selected projects, and initial/settled layout frames.
  The existing project-list/history regression also passed.
- Built the workspace binaries and examples with `terminator/test-support`.
  Native `project-sidebar` fixtures passed at normal 1x and narrow 2x sizing;
  inspected both restored-project screenshots and confirmed the indentation.
  Removal, restoration, and GUI restarts preserved fixture shell/editor PIDs,
  unsaved editor content, saved file bytes, and project layouts.
- Captures: `/tmp/terminator-indent-native-1x/project-sidebar/` and
  `/tmp/terminator-indent-native-2x/project-sidebar/` (five PNGs each).
  Fixtures used isolated temporary state; the sandbox initially blocked daemon
  socket startup, and both native runs passed outside the sandbox.
- `cargo fmt --all --check` and `git diff --check` passed. Linux native rendering
  was not tested.

## Cargo-husky and master CI (2026-09-14)

- Added cargo-husky 1.5.0 with a tracked pre-commit hook and shared
  `scripts/check.sh` commands for fmt, compiler checks, build, and strict Clippy.
  The installed `.git/hooks/pre-commit` passed end to end on macOS with Rust
  1.97.1, checking all workspace targets and features with the lockfile.
- All 121 workspace tests passed with isolated temporary application state.
  The initial sandboxed run failed socket/notification tests; the unrestricted
  rerun passed without Rust source changes.
- `actionlint` 1.7.12, shell syntax checks, and `git diff --check` passed.
- New CI runs checks and tests on macOS and Linux for master pushes, pull
  requests targeting master, and manual dispatch, using Rust 1.95.0. Hosted
  execution and the pinned CI toolchain were not validated locally. No native
  GUI smoke tests, release, signing, or deployment was performed.

## Release dependency caching (2026-09-10)

- Replaced download-only caching with `Swatinem/rust-cache@v2`, including
  compiled dependencies and separating runner/target combinations. Toolchain,
  manifests, lockfiles, and build configuration contribute automatic cache keys.
- Default-branch pushes run the same four-platform packaging builds to populate
  caches accessible to release tags. Other branch pushes skip preparation;
  default-branch builds do not create tags, upload artifacts, or publish releases.
  This adds four native builds per default-branch push.
- `actionlint`, Ruby YAML parsing, all five multiline shell blocks checked with
  `bash -n`, and `git diff --check` passed. Executing branch preparation locally
  emitted only the current commit SHA and exited before any tag/API operations.
- No hosted workflow was triggered. Cache hits, archive sizes, and build-time
  improvements remain unmeasured; local Rust builds do not verify hosted caches.

## Native release workflow (2026-09-10)

- `actionlint` 1.7.12 passed for `.github/workflows/release.yaml`.
- YAML parsing, `bash -n` for every shell block, and `git diff --check` passed.
- Six isolated temporary-Git scenarios exercised the workflow's preparation
  script: matching annotated tag, version mismatch rejection, manual retry,
  existing tag at a different commit rejection, missing push tag rejection, and
  manual tag creation with an asserted API request (remote mutation stubbed).
- No tag, release, or workflow run was created on GitHub. The four native release
  builds, archive checks, signing checks, and uploads await their first hosted
  run. No GUI, PTY, or live-provider validation was performed for this CI change.

## Project sidebar removal and flat Markdown header (2026-09-10)

Projects now expose **Remove project from sidebar** on right-click. Removal is
saved in navigation preferences and preserves project/session records, layouts,
files, running PTYs and unsaved buffers. **Removed** restores an entry; reopening
the folder or explicitly navigating to a session also reveals it. Folder reopening
recognizes saved path aliases and reuses the original project identity. Removing
the last visible project leaves an empty selection, including after GUI restart.

Markdown headers now put the filename, flat Edit / Preview / Split tabs, refresh
icon and pane X on one row. Tab selection uses the existing flat fill/underline
style. The filename retains its rename/context actions; other controls have
separate hit targets. Long filenames yield space to the controls.

- All **121 workspace tests** passed with all features and the lockfile. Added
  tests cover hide/restore persistence, late folder-open results, path aliases,
  one-row geometry and independent mode/refresh/close clicks.
- `cargo xtask gui project-sidebar` passed with two projects, two shells and an
  unsaved Neovim editor. Active-project removal, removal of every entry, GUI
  restart and restoration preserved all three original PIDs, file bytes, dirty
  state and both original tabs. The final empty-state text was also captured.
- `cargo xtask gui markdown` passed at **1x** and **2x with `--narrow`**. The
  fixture checks the header's shared row and nonoverlapping controls, along with
  mode switching, refresh, unsaved preview, buffer identity and safe close.
- Formatting, all-target/all-feature Clippy with warnings denied, and locked
  workspace/test-support builds passed. Inspected captures:
  [Markdown header](screenshots/markdown-header.png),
  [narrow Retina header](screenshots/markdown-header-2x.png),
  [removed projects after restart](screenshots/projects-removed.png).

## Markdown prompt timeout and Preview by default (2026-09-10)

A read-only fast-mode query of the two live README editors found one in normal
mode and the other in `rm` with `blocking: true`: Neovim's pager prompt. Ordinary
`--remote-expr` evaluation waits behind that prompt, causing the reported two-second
timeout. The existing prompt was inspected without sending it input.

The GUI now talks directly to the existing Neovim socket with MessagePack. It
checks fast `nvim_get_mode` before `nvim_exec_lua`, applies a 400 ms response
deadline and byte/depth limits, and never queues buffer evaluation behind a known
blocking prompt. While updates are paused, it preserves the last live/unsaved
snapshot or renders a clearly labeled saved-file preview. Refresh retains that
snapshot. Polling resumes live content once the editor is ready. The preview does
not answer prompts, save files, or restart editor processes.

New Markdown tabs now default to **Preview**. Explicit Edit and Split choices
are persisted, including an explicit Edit choice across GUI restarts.

- All **116 workspace tests** passed, including new coverage for blocking-editor
  fallback, unsaved-cache preservation through Refresh, Preview defaults, explicit
  Edit persistence, RPC response identity, deadlines and response size limits.
- `gui markdown-busy` passed with a real Neovim pager prompt, rendered saved-file
  fallback, and resumed live preview on the same editor PID. The preserved
  previous GUI reproduced the exact red two-second timeout with this fixture.
- The updated `gui markdown` passed initial-click Preview, Edit restoration,
  live unsaved rendering, switching modes, paused unsaved Refresh, and the existing
  buffer-identity, input-focus and cancel/save-close checks. The real pager is
  answered only by the isolated fixture after checking the paused preview.
- Formatting, all-target/all-feature Clippy with warnings denied, and locked
  workspace/test-support builds passed. Inspected captures:
  [readable preview during a prompt](screenshots/markdown-prompt-preview.png),
  [unsaved preview after Refresh](screenshots/markdown-prompt-unsaved.png).

Native checks used isolated macOS sessions. No live user editor prompt, buffer,
daemon or configuration was changed. A fresh GUI build is sufficient; the running
daemon does not need replacement. Linux was not exercised.

## Native Markdown Edit / Preview / Split (2026-09-10)

Markdown file sessions now provide three presentation modes using the same
Neovim process. The GUI renders previews with `egui_commonmark` 0.25.0, reads live
unsaved text through the existing Neovim socket, and stores per-session mode
preferences without changing dock identities or daemon IPC. Edit remains the
default. Split has a resizable divider; Preview releases only the GUI attachment.
The regular Neovim configuration and existing close/save lifecycle are retained.

- All **111 workspace tests** passed (`--workspace --all-features --locked`),
  including seven new Markdown/image tests for relative references, unsupported
  URL schemes, file changes/errors/size bounds, stale updates, refresh recovery,
  preview keyboard focus, and background image reload/release. Preference tests
  also verify old settings default safely and independent modes round-trip.
- `cargo xtask gui markdown` passed at **1x** and at **2x with `--narrow`**.
  Real GUI typing updated the live unsaved preview without changing disk bytes.
  Clicking and typing in the preview did not edit the buffer, both while split
  and with the editor hidden. Mode switching and GUI restart retained the exact
  original editor/shell PIDs and created no duplicate session.
- The native fixture changed the original file buffer while selecting a different
  scratch buffer in Neovim. The preview updated from the correct file. The path
  includes spaces, an apostrophe and Unicode. It also verified dirty Preview
  close → Cancel preserves edits, and Save and close writes them before ending
  only the editor. Standard size uses the top-level X; narrow size uses the pane X.
- `cargo xtask gui workspace-tabs` passed after extracting the shared terminal
  renderer, including ordinary Rust-file opening, splits, restoration and close.
- Formatting, all-target/all-feature Clippy with warnings denied, and locked
  workspace and test-support builds passed. Captures were inspected:
  [live split](screenshots/markdown-split.png),
  [preview](screenshots/markdown-preview.png),
  [narrow Retina split](screenshots/markdown-split-2x.png).

Fixtures used isolated data/config directories and real Neovim on macOS. No live
user session, daemon, configuration or hook installation was replaced. Linux was
not exercised. Custom terminal editors use a saved-file preview when no Neovim
socket is available; this fallback has focused file-reader coverage. Preview text
is bounded to 1 MiB, and local images reuse the existing bounded decoder. Remote
images show alt text; browser HTML, Mermaid and typeset math are outside this
implementation. The feature does not require restarting a running older daemon.

## Split/file opening after a checkout move and brighter icons (2026-09-10)

The fresh `workspace-tabs` native fixture passed before changes. Read-only
inspection of the user's live daemon and saved state instead found the project,
session working directories, and daemon executable still addressed the removed
`RustroverProjects/my-ai/terminator` checkout. Both shell and editor creation
require an accessible working directory and the helper beside the running daemon.

The local repair is a compatibility symlink from that missing path to
`RustroverProjects/terminator`. It restores access for the running daemon and
existing shell hooks without replacing the daemon or rewriting session records.
A subsequent read-only snapshot confirmed all 17 original live sessions retained
their PIDs and lifecycle, all live working directories resolved, and the old helper
path was executable. Keep this alias while those sessions use the old location.
No live session was created or stopped for validation.

New builds identify the exact missing working-directory/helper path in creation
errors and explain recovery after a move. Navigation, menu, project, file, tab,
and close icons now use near-white `#F2F4F8`; Git/status text and badges keep their
meaningful colors. [Split and bright icons](screenshots/split-file-opening.png),
[file opened from its menu at 2x](screenshots/split-file-opening-2x.png).

- All **104 workspace tests** passed with all features and the lockfile. The new
  icon test inspects painted SVGs with no hover and muted text. Existing request,
  click, asynchronous ownership and editor lifecycle tests also passed.
- The new `gui split-file-opening` fixture passed at **1x and 2x** with real PTYs
  and Neovim. It checks missing-directory failures leave inventory/PIDs intact,
  then verifies four native split-menu actions with correct tree orientation and
  pane placement, a double-click creates one editor, normal file-menu opening
  creates its own top-level tab, and editor-split opening shares the shell tab.
- The new fixture failed against the previous daemon binary because its error
  omitted the missing path and recovery instruction. The initial sandboxed full
  suite timed out in the existing macOS watcher test; the full run with native
  filesystem notifications passed.
- Locked workspace/test-support builds, formatting, and all-target/all-feature
  Clippy with warnings denied passed. Native captures were visually inspected.

Native actions were exercised in isolated fixtures on macOS, not in the user's
live sessions. Linux and live-provider behavior were not exercised. The running
older daemon was preserved; the improved errors apply when a new daemon is
started normally after its live sessions are no longer needed.

## Diff compatibility with a running older daemon (2026-09-09)

The reported “failed to fill whole buffer” came from sending `CreateReview` to a
pre-feature daemon. Read-only inspection found daemon processes started before
the feature build; the live default daemon's snapshot also omitted the review
session field. Older servers deserialize the request before dispatch and close
unknown variants without replying, leaving the GUI with a raw EOF error.

The running daemon now advertises `nvim-review-v1` in its snapshot capabilities.
Missing capabilities deserialize as empty. New GUIs use the existing local diff
renderer with older daemons and an explanatory status message, without sending
`CreateReview`, starting an editor, or restarting anything. Daemon startup replaces
persisted capability data with the features that binary actually supports.

Formatting, Clippy, the locked build, and all 61 workspace tests passed. Added
regressions cover legacy/new snapshot decoding and both staged/working diff
requests without the capability. `review_smoke.py` passed against the updated
daemon, including capability advertisement and both Neovim review modes.
`legacy_diff_smoke.py` passed native Git-menu clicks through an isolated proxy
that strips capabilities and closes unsupported requests like the old daemon:
zero unsupported requests, rendered diff content, no error, and the original
shell PID remained alive. [Inspected screenshot](screenshots/legacy-daemon-diff.png).

The full `integration.py` PTY and conditional-snapshot compatibility checks also
passed. The local debug macOS package was rebuilt and its deep/strict code
signature verified.

This compatibility behavior was tested on macOS. No live daemon or user session
was restarted, and no hooks were changed.


## Bundled Neovim Git reviews (2026-09-09)

New Git diff actions launch pinned CodeDiff in a separate Neovim PTY/top-level
tab. The daemon builds and embeds the Lua runtime and native diff library; no
user plugin install or first-use download is needed. Review sessions use a
separate profile and two read-only snapshots. The ordinary editor setting is
unchanged. Old persisted native diff tabs retain their existing renderer.

Validation on macOS arm64 with Neovim 0.12.3:

- Formatting, Clippy (`--workspace --all-targets --all-features -D warnings`),
  locked workspace build, and all **59 workspace tests** passed. New regressions
  cover partial staging, rename/deletion, unborn HEAD, untracked files, binary
  rejection/size limits, linked-worktree indexes, explicit conflict rejection,
  and distinct review tabs whose asynchronous creation retains project ownership.
- `scripts/integration.py` passed real-PTY lifecycle/reconnect/hooks/recovery
  checks and conditional snapshot compatibility checks.
- `scripts/review_smoke.py --gui` passed real Neovim PTY checks: exact staged and
  working-tree sides, literal filenames containing spaces/quotes/Unicode/`|`,
  both buffers read-only after layout switching, no user init loaded, operation
  with an unavailable ordinary editor setting, q exit, snapshot cleanup, and
  unchanged Git index/status/file bytes and original shell PID.
- Native menu actions opened reviews in distinct top-level tabs at 1x and 2x.
  Clicking each review tab X closed it without a session prompt and preserved
  the original shell/layout. Captures were inspected:
  [1x](screenshots/nvim-review-1x.png), [2x](screenshots/nvim-review-2x.png).

The local debug macOS package was built with `scripts/package.py --debug`.
`codesign --verify --deep --strict` passed, and the package contains CodeDiff,
VSCode and utf8proc attribution. The packaged daemon also passed the standalone
review PTY fixture using its embedded runtime. No package was installed.

The first PTY probe exposed CodeDiff resetting the right buffer's editability;
post-setup and layout-event protection corrected it, and regression checks pass.
A sandboxed workspace run timed out in the existing native watcher test; the
complete suite passed with native notifications available. The initial native
fixture incorrectly used the six-pane helper for one pane; the helper now
supports both fixture sizes, and the final native runs passed.

Reviews are snapshots, refreshed by reopening. This is a two-way review feature,
not a merge editor: conflicts, binary/non-UTF-8 data, symlinks/submodules and files
over 1 MiB are rejected. Linux, other Neovim versions, cross-architecture
Neovim, and a new load comparison were not exercised. All test daemon/config/Git
state was isolated; user hooks and the live daemon were not replaced.


## File-only close behavior (2026-09-08)

File-only tabs and editor-caption X buttons now check buffers off the render
thread. Clean editors receive a normal Neovim `:qa`, which also protects against
edits arriving after the status check. Unsaved buffers show file-specific Save
and close / Discard changes / Cancel choices. Shell or active-agent tabs retain
the session-termination prompt. Unknown editor status never silently discards
changes. Unrelated terminals stay interactive during editor-close checks.

Double-click file opening ignores the second click, avoiding duplicate editor
processes and swap-file prompts. The classification regression and Clippy passed.
The full workspace suite passed (55 tests). The native `file_close_smoke.py`
verified a double-click creates one editor, clean files close directly, dirty
files can cancel then save/close, and every original shell PID remains running.
An initial idle screenshot timed out after the close itself completed; the final
fixture checks editor/layout completion directly and passed. All test state was
isolated, and no live user session or hook configuration was changed.

## In-file unsaved close bar (2026-09-14)

Dirty file close no longer uses a floating `"Close file"` window. A red in-pane
bar offers Save and close / Discard changes / Cancel; other terminals keep
keyboard focus. Extra close while the bar is up does not start another Check.
Discard treats `Stopping` as closed so the prompt does not return. Clippy
passed with warnings denied. Terminator unit tests passed (105). Native
`cargo xtask gui file-close` passed, including an `unsaved-close-bar` capture
of the bar over a dirty buffer. Isolated harness only; live daemon untouched.

## Flat tab strip and inline naming (2026-09-08)

The top-level strip now uses flat 32-point tabs, a high-contrast terminal icon,
visible X controls, and a muted active underline. Removed the separator widget
and vertical item spacing between the tab strip and pane area, leaving a 1-point
boundary. Pane-caption spacing is also reduced.

The rename popup is removed. Renaming starts inline in the workspace-tab label,
pane caption, or Projects row that invoked it. Existing text is selected on entry;
Enter saves, Escape cancels, and valid edits save on focus loss/navigation.
Terminal input remains suppressed while editing a title.

The inline rename regression passed for Enter/save and Escape/cancel on all three
surfaces. The full workspace suite (54 tests), formatting and Clippy passed.
`scripts/inline_rename_smoke.py` verified native renaming on all three surfaces
without changing shell PIDs. An initial native capture timed out; the repeated
run completed and produced the inspected [flat layout](screenshots/inline-tabs/renamed.png)
and [inline editing](screenshots/inline-tabs/editing-inline.png) captures.
No live sessions, user hook configurations, or other projects were changed.


## Focus fade and editor close button (2026-09-08)

The focused pane keeps its full 2-point accent outline for 200 ms, then fades over
one second to a 1-point outline at approximately 27% opacity. Repainting is
requested during the transition; steady focus does not restart the animation.
File-editor captions now include an X button with a Close editor tooltip, using
the existing close/save choices. Historical editor views close directly.

The fade regression and Clippy passed. `scripts/focus_editor_close_smoke.py`
clicked the native editor X and confirmed termination, verified removal of only
that editor view, and verified every original shell remained running with the
same PID. Captures show [initial emphasis and X](screenshots/focus-and-close/strong-border-editor-x.png)
and the [soft steady border after editor close](screenshots/focus-and-close/soft-border-editor-closed.png).
All fixture sessions and configuration were isolated.


## Top-level workspace tabs (2026-09-08)

Legacy layouts are wrapped intact into a single initial tab. The versioned layout
JSON includes the selected top-level tab and all split trees, and unknown versions
are never overwritten. SQLite and the daemon request protocol are unchanged.
Closing a tab can background its sessions; sidebar navigation restores the same
process and selects the correct tab. Editor exit only removes its own view and
returns to the other tab's latest pane focus.

- **52 workspace tests passed**, covering migration, independent split/focus
  persistence, sidebar routing, delayed split ownership, editor exit, close
  behavior and unknown-layout protection, alongside existing regressions.
- Formatting, Clippy with all targets/features and warnings denied, and native
  test-support builds passed.
- `scripts/workspace_tabs_smoke.py` passed twice with actual Neovim and PTYs:
  Explorer creates a separate top-level editor tab; splitting the original tab
  leaves the editor layout unchanged; restart restores both tabs; closing a tab
  with Keep running preserves its PID; sidebar reopening reuses that editor PID;
  `:q` preserves all original shell PIDs and their split layout.
- The 50-session/six-pane native smoke passed after legacy-layout migration,
  including Neovim input/save, font/navigation restart preferences, and unchanged
  original shell/editor PIDs after GUI exit.

Captures: [editor tab](screenshots/workspace-tabs/independent-editor.png),
[restored terminal splits](screenshots/workspace-tabs/restored-shell-layout.png),
[after editor exit](screenshots/workspace-tabs/editor-exit-preserves-workspace.png),
[50-session smoke](screenshots/workspace-tabs-50/native-six-panes.png).

The local debug macOS package was rebuilt. No installation, live-session
termination, hook installation, Linux desktop run, or fresh load benchmark was
performed for this UI change. Earlier pane-level-tab fixtures describe the older
UI; `workspace_tabs_smoke.py` is the current tab-hierarchy regression.


## Pane border titles (2026-09-08)

Lower panes now reserve an 18-point caption row inside the top border. It shows
the current terminal title, uses the accent color for the selected pane, and
truncates long titles with a full-title tooltip. The caption focuses its pane;
its context menu and double-click retain the existing rename actions. Top-row
panes retain their existing tab titles without duplication.

Clippy passed. An isolated six-shell native capture verified the renamed title
and its placement above terminal content:
[border title capture](screenshots/pane-border-title.png).


## Focus, rename, editor isolation and split cleanup (2026-09-08)

- Focused terminal panes have a 2-point accent border (blue by default).
- A shared rename dialog is accessible from terminal, tab and Projects-row menus,
  plus a double-click on a top tab. It uses the existing persistent Rename RPC.
- Editor creation captures the originating pane and never reuses a shell process.
  Lower panes receive a separate editor split; top panes receive a new tab.
- Newly ended sessions are removed from the dock, collapsing empty split nodes.
  Editor exit restores its originating live tab without stealing another project's
  focus. Startup also removes stale ended panes. Explicitly reopened History views
  remain available and no historical records are deleted.

Validation: 46 workspace tests passed, including editor origin restoration,
independent project focus, all four split-close directions, stale-pane cleanup,
and rename targeting. Formatting and Clippy with warnings denied passed.
`scripts/editor_lifecycle_smoke.py` opened an actual Neovim editor from Explorer,
verified a distinct PID and seven dock tabs, sent `:q`, verified restoration to
six tabs with every original shell PID intact, and renamed a terminal through its
Projects row. Some early runs exceeded intermediate layout-save waits; the final
instrumented fixture passed three consecutive runs. The [native capture](screenshots/editor-lifecycle.png) shows the renamed
terminal and focus border. Tests used isolated state; live sessions and user hooks
were untouched. Linux native behavior was not rerun for this change.


## Explorer file click regression (2026-09-08)

Explorer file rows now open an editor tab on a single primary click rather than
requiring a double-click. The shared row owns the icon, label and empty space;
right-click retains the existing file action menu. A headless pointer regression
failed before the change and passes afterward at all three row positions, checking
that each click queues exactly one editor creation with no split. Clippy passed.

## Terminal row click regression (2026-09-08)

The selectable label painted over a sidebar row intercepted clicks on its text.
The label is now painted directly, so the full row owns icon, text and empty-space
clicks and invokes the existing terminal/project navigation. A headless egui pointer
regression reproduced the failure on the label before the fix and passes at all
three positions after it. Navigation regressions and Clippy also pass. This is
input-routing evidence; no new native screenshot was needed for the unchanged layout.


## Flat UI follow-up (2026-09-08)


Top-edge panes retain tabs, +, dropdown and directory/editor controls. Lower
panes have no header strip and retain right-click actions, including tab
selection when multiple tabs share a pane. The new ancestry regression covers
nested horizontal and vertical splits. Clicking an existing Git file opens its
editor; explicit staged/working-tree diff actions remain available. Deleted
entries still open their diff.

The attention bar checks managed-hook status off the render thread at startup.
When no hooks or agent events are present it offers **Set up hooks** instead of
claiming all work is caught up. No user hooks were installed in this run.

Validation on macOS/arm64:

- **39 workspace tests passed** and **three terminal-widget tests passed**,
  including copying offscreen history while retaining newlines.
- Formatting, all-target/all-feature Clippy with warnings denied, and builds
  passed. Existing real-PTY coverage remains applicable to unchanged daemon
  behavior; the native smoke exercised the changed widget against real PTYs.
- `scripts/ui_flat_smoke.py` passed at 1x, 2x and narrow width: +/dropdown creation,
  persisted History, settings, Git single-click editor opening, terminal hover
  editor split, and splitting a lower pane through its right-click menu.
- The **50-session/six-pane** smoke passed, including native Neovim input/save,
  original PIDs after GUI exit, and persisted user font/navigation preferences.
- Fixture windows now have a test-only repaint clock, explicit pixel-size setup,
  and visibility handling. This resolved intermittent idle native captures and
  lets timed raw pointer input run without physical mouse movement. Normal builds
  exclude this test support.

Captures: [workspace](screenshots/flat-100/pane-controls.png),
[settings](screenshots/flat-100/settings.png),
[terminal menu](screenshots/flat-100/context-menu.png),
[hover actions](screenshots/flat-100/hover-menu.png),
[Git opening](screenshots/flat-100/git-open.png),
[2x Git](screenshots/flat-200/git.png),
[narrow settings](screenshots/flat-narrow/settings.png),
[50-session smoke](screenshots/flat-50-sessions/native-six-panes.png).

A local debug macOS package was rebuilt. No installation, live-daemon replacement,
Linux desktop run, or live-provider event verification was performed.

## Plan 3 implementation evidence (2026-09-08)

This section covers the current UI/configuration/performance changes. Earlier
sections below describe previous revisions and do not establish current Linux or
live-provider behavior.

- `cargo fmt --all --check`, workspace Clippy with all targets/features and
  warnings denied, workspace build, and the binaries/examples test-support build
  passed on macOS/arm64 with Rust 1.97.1.
- **38 workspace tests passed**, including TOML defaults/comment preservation,
  external-edit conflicts and invalid values, preview/cancel, persisted History
  expansion, pane removal during asynchronous creation, stale refresh results,
  partially staged diffs, subprocess overflow/deadlines/inherited pipes,
  legacy process identity, snapshot envelopes/generation, and history
  rotation/retention/clear/remove ordering.
- **Two additional vendored terminal tests passed** for quoted spaces,
  punctuation, wrapped logical lines, scrolling and wide-cell hit testing.
- The native filesystem test passed for atomic save/rename, deletion, suspended
  hidden panels and immediate refresh on reopening. macOS FSEvents were
  suppressed by the execution sandbox; this test and the complete test suite
  passed with native event access outside it. Error fallback remains covered by
  code inspection; no Linux watcher failure was injected.
- The real-PTY integration suite passed: reconnect keeps shell PID, cwd preserves
  ownership, hooks/dismissal/authentication, blocked-input Stop, retained history,
  restart without relaunch, conditional `Unchanged`, and legacy full snapshots.
  The archived old daemon also accepted and ignored the new envelope hint.
- The existing **50-session/six-pane** native smoke passed, including Neovim
  input/save, original PIDs after GUI exit, font preference persistence, and
  restart navigation preferences.
- Extended native raw-pointer fixtures passed at **1x, 2x, and 900-point narrow
  width**: click pane +, click dropdown then Split right, expand History and check
  persistence, inspect Settings and Git, hover a printed relative path, and click
  Open in editor split to open the originating project's file. Narrow settings
  height is bounded to leave Apply/Cancel visible. These are native renderer and
  synthetic input results, not physical-device/accessibility certification.

Screenshots (actual native captures):

- [50 sessions / six panes](screenshots/plan3-50-sessions/native-six-panes.png)
- [Pane controls](screenshots/plan3-100/pane-controls.png),
  [History](screenshots/plan3-100/history.png),
  [Settings](screenshots/plan3-100/settings.png),
  [hover actions](screenshots/plan3-100/hover-menu.png)
- [Git at 2x](screenshots/plan3-200/git.png),
  [narrow settings](screenshots/plan3-narrow/settings.png)

### Bounded before/after comparison

Baseline source: archived Git commit `61d4cb890c1360f74495525ca42583283dc6523d`.
Both builds ran sequentially for 30 seconds with isolated daemon state, 50
sessions, six subscribers, twelve output-producing shells and 100 ms snapshot
requests. No GUI rendered during this load comparison.

| Measurement | Baseline | Updated |
| --- | ---: | ---: |
| Snapshot requests | 290 | 290 |
| Snapshot response frame bytes | 5,614,690 | 23,746 |
| Unchanged responses | 0 | 289 |
| Snapshot p50 | 7.256 ms | 6.379 ms |
| Snapshot p95 | 12.763 ms | 11.180 ms |
| Peak daemon RSS | 42,544 KiB | 43,376 KiB |
| History files observed | 413 | 50 |
| History metadata changes observed | 2,948 | 1,104 |

Response bytes decreased by **99.6%**. Peak RSS was approximately unchanged
(832 KiB higher). History activity is 100 ms filesystem metadata sampling, not a
kernel file-open/write trace. These measurements do not establish GUI latency,
long-term memory behavior, or production load. The shutdown flush and later GUI
polish do not change the measured steady-state daemon paths.

A separate short GUI fixture counted actual helper invocations through isolated
PATH wrappers. Each visibility case lasted six seconds:

| Helper calls | Baseline | Updated |
| --- | ---: | ---: |
| Git with Explorer visible | 12 | 6 |
| Git with sidebar hidden | 10 | 0 |
| ps for one hook ancestry lookup | 5 | 1 |

Machine-readable evidence: [before](plan3-load-before.json),
[after](plan3-load-after.json), [helper counts](plan3-command-counts.json).
Reproduction scripts: `scripts/compare_load.py`, `scripts/command_counts.py`,
`scripts/ui_plan3_smoke.py`. Helper counts are from their own fixtures, not
estimated kernel process counts during the 30-second workload.

### Implementation and remaining platform limits

Revision increments were checked across session creation/exit, cwd, rename,
layouts, selection, settings, hook/notification state, truncation and degraded
storage. The missing history-queue saturation increment was fixed. Terminal
bytes stay on the PTY stream and do not force full metadata snapshots.

History retains the existing segment format and reads legacy files. Its worker
owns buffered writers, ordered clears/removals and flush barriers; it rotates at
4 MiB/five minutes, flushes every 250 ms and checks age every 30 seconds. A
removed-session tombstone rejects late producer messages. Shutdown waits for a
history flush before exiting.

No installation or live-daemon replacement was performed. The package is a
local macOS development bundle. Current Linux desktop/Wayland behavior,
provider-specific live hooks, linked-worktree watcher events and physical
Cmd/Ctrl-click input have not been exercised in this run. Linked-worktree Git
metadata roots and modifier handling were inspected in code. Persistent state
subscriptions, parser consolidation and which/crossterm replacements remain
deferred as planned.

## Environments

- macOS 26.6.2 (25G83), Apple Silicon/arm64, Rust 1.97.1.
- Linux: official `rust:1.97-bookworm` container, Debian 12/arm64, native X11 rendering under Xvfb. The image digest used was `sha256:0e2bcaef56d041a486784e54104a81aebe0da44bd03019bd70bc0401e42e4a97`.

## Passing checks

- Workspace formatting and Clippy with all targets/features and warnings denied.
- 14 focused Rust tests: layout round trips, path/line parsing, zsh/bash/sh executable preference and fallback, notification/state separation, duplicate/late events, recovery, frame-size rejection, shell quoting, SQLite, safe replay, and non-destructive JSON/TOML hook installation.
- Real-PTY integration on macOS and Linux: same shell PID after detach/reattach, directory changes without project reassignment, hook delivery, dismissed notification retaining waiting state, invalid authentication rejection, persisted layouts/output, and daemon restart without automatic process launch.
- A regression check verifies that stopping a session remains responsive when a large paste blocks its PTY writer.
- macOS native renderer capture with **50 live sessions and six visible panes**, including embedded Neovim. Test-only synthetic keyboard events travel through the actual widget → PTY bridge → daemon → Neovim and save an isolated fixture. GUI exit retains the original session PIDs.
- Linux native renderer capture under Xvfb with six visible panes and Neovim; the same input/save and GUI-exit preservation assertions pass.
- Muse 1.0.3-R2198.1 offline echo provider: real SessionStart/UserPromptSubmit/Stop/SessionEnd hooks remain one correlated invocation, deliver completion, and retain a resume template. Muse removes the terminal variables from hooks; the test exercises the verified-ancestor fallback.

The native captures are generated at `.artifacts/native-six-panes.png` on macOS and `target/linux/artifacts/native-six-panes.png` by the container run. They show actual rendered terminal/editor contents, not a mockup. Synthetic focus/input exercises the application path but is not proof of every physical keyboard or accessibility interaction.

## Bounded workload

An initial daemon revision completed **600.14 seconds** with 50 sessions, six attached streams, twelve output-producing shells, and no model/network calls:

| Measurement | Result |
| --- | --- |
| Snapshot RPC p95 | 13.17 ms |
| Peak daemon RSS | 208,576 KiB (about 204 MiB) |
| Bytes delivered to the six subscribers | 1,177,618 |

The report is `.artifacts/load.json`. This run preceded later terminal-query, native-dialog, and shutdown refinements; the final code is covered by the subsequent functional/native regressions. It is transport/resource evidence, not a ten-minute GUI benchmark or indefinite leak proof.

## Limits of this evidence

- Input-to-paint p95, project-switch p95, hardware GPU frame rate, and the proposed aggregate memory ceiling have not been established by instrumented measurements.
- Native picker calls use `rfd` with the current directory and parent window, and both platform builds pass. Automated selection/cancellation through real macOS or Linux desktop picker UI was not completed.
- OS notification permission prompts and click activation need a real logged-in desktop validation matrix. In-app hook notifications are covered by tests.
- Linux testing used X11/Xvfb; a real Wayland desktop and additional CPU/OS distributions are not covered.
- Claude/Codex/OpenCode/Grok installed versions and public schemas were inspected, and installer/normalizer fixtures pass. OpenCode permission/question v1 and v2 payloads are covered by isolated normalizer tests; the dual-entry plugin is not exercised against a live OpenCode CLI. No paid provider model runs were used. Their complete live event combinations remain provider/version-specific validation work.
- Custom shell startup arrangements, every user's Neovim plugin set, and vendor-specific terminal extensions are not exhaustively tested. The app deliberately loads the user's editor configuration; a user-configured `Lexplore` startup action can add an editor-side file tree.

No agent accounts/configurations were changed during validation. Hook installation tests used isolated fixture directories. No deployment, publication, notarization, or external message sending was performed.

## Project navigation / Islands implementation — 2026-09-08

This section supersedes the earlier 14-test count for this change. Current checks:

- Formatting and warnings-denied all-target/all-feature Clippy pass.
- **21 Rust tests** pass on macOS and Linux, including cancellation/error,
  delayed selection result, A→B→A split/focus, hidden-session ownership/context,
  sidebar/scope/expansion restart, bounded width, unsupported preference schema,
  and migration acknowledgment regressions.
- `python3 scripts/integration.py` passes on both platforms. Added real-daemon
  checks open B then A via a symlink and the canonical path without duplicating
  projects or changing session IDs/PIDs; invalid directory/file paths preserve
  selection. Existing real-PTY, hook, history and recovery assertions still pass.
- Native fixtures at **1 and 2 pixels per logical point**, with **50 live sessions,
  six panes and embedded Neovim**, pass on Linux/X11 under Xvfb. macOS captures
  at both scales also passed before the final shutdown flush; final-run results
  are recorded below. Fixtures verify saved Neovim input, unchanged shell/editor
  PIDs and six persisted tabs after GUI exit.
- Native restart checks set an existing font size to 16, verify migration to 13
  and its persisted marker, change to 18, and reopen the GUI to verify 18 remains.
  Git/collapsed sidebar, width 370, All projects and collapsed project expansion
  also survive reopening. Settings use isolated shell/editor fixtures.
- The first native run exposed a nested font lock in bold glyph rendering; it was
  fixed before successful captures. Initial 200% captures used undersized physical
  windows; the fixture now scales its initial window and Linux uses a 3200×2000
  Xvfb display. macOS limits the physical window height to the available desktop.

Implementation captures (native renderer, no personal project/session data):

| Platform | 100% | 200% |
| --- | --- | --- |
| macOS | [Six panes](screenshots/macos-100/native-six-panes.png) | [Six panes](screenshots/macos-200/native-six-panes.png) |
| Linux X11 | [Six panes](screenshots/linux-100/native-six-panes.png) | [Six panes](screenshots/linux-200/native-six-panes.png) |

Restart captures are alongside each image as `native-restart.png`. Visual inspection
of native captures finds legible regular/bold glyphs, bounded tab clipping and aligned
block cursors. Terminal text wraps/clips at its PTY boundary; Neovim retains its own
colors. The test intentionally edits only its temporary source file.

Coverage limits: picker cancellation/errors and delayed results are exercised at the
GUI update/state boundary, not by driving OS picker dialogs. Existing-daemon support
uses unchanged Snapshot/SelectProject IPC; an older daemon binary was not separately
exercised. Sidebar state/scope and hidden-session navigation have Rust/serialized
restart coverage, not a complete physical pointer/accessibility interaction matrix.
Mouse reporting and selection share the measured integer geometry in code; exhaustive
mouse coordinate, selection-drag, Unicode/wide-glyph and physical keyboard coverage
is not established. No Wayland or paid live-provider checks were run for this change.
The earlier bounded load report predates this styling work; no new soak is claimed.

Unrelated local `LICENSE`, `AGENTS.md` and planning edits were preserved. No live user
daemon was restarted, and no personal Neovim configuration or agent credentials were
modified. Font release provenance and licenses ship with the package.

Final-run outcome: Linux passes both scales after the shutdown queue flush. macOS
passed both scales before that final flush, but subsequent final-code attempts timed
out before capture. Test-only stage logging confirms the first frame initialized;
a two-second sample of the isolated GUI found the main thread waiting in the AppKit
native event loop, with the IPC worker alive (not the earlier font-lock deadlock).
This desktop/event-delivery limitation remains unresolved; final macOS smoke after
shutdown-flush changes is therefore **not claimed passing**. Existing macOS images
are the successful pre-flush captures: 1440×900 at 100%, 2880×1304 at 200% (desktop
height constrained). Final Linux images are 1440×900 and 2880×1800.

`python3 scripts/package.py` rebuilt the optimized macOS bundle at
`target/package/Terminator.app`, signed ad hoc with bundled font licenses/provenance.
This is a local bundle build, not an installed-app launch, notarization or publication.

## Tab bar / Explorer follow-up — 2026-09-08

Added a native dock-tab **+** action targeting the clicked pane, persistent
**Show ignored files** (off by default), and horizontal folder/agents/branch icons
at the top of the right sidebar. Git ignore classification uses batched,
NUL-delimited `git check-ignore --stdin -z` outside rendering. Git metadata is
hidden with ignored entries; ordinary dotfiles and the `.gitignore` file remain
visible. The toggle is applied to cached entries immediately.

Formatting, warnings-denied workspace Clippy and all **22 Rust tests** pass.
The new Git fixture covers ignored directories/files, negation, tracked files,
ordinary dotfiles and `.git` metadata. No daemon changes or live-session restarts
were needed. Previous vertical-strip captures above describe the earlier revision.

The follow-up macOS native six-pane smoke and restart fixture passes, including
Neovim input/save, unchanged session PIDs and preference persistence. Inspected
[current native capture](screenshots/sidebar-horizontal/native-six-panes.png):
all six tab bars expose +, and the horizontal icon row and ignore toggle are visible.
Physical clicking of every new control and Linux native rendering were not rerun.
The optimized app bundle was rebuilt and signed ad hoc.

## UI cleanup and external editors — 2026-09-09

Implemented the ten-item root plan: project tabs share a 40-point window header,
with project/window controls on the left and Explorer/Agents/Git/Settings on the
right. The toolbar is removed; `+`, existing split menus/shortcuts, Explorer,
and configurable `command+O` provide the actions. Connection state occupies the
bottom status row. Attention defaults to the right sidebar and migrates once,
only after the existing Settings request is acknowledged. Failed updates retry
with a delay; in-flight requests do not duplicate. Later placement choices survive
restart. IPC, SQLite, workspace layout versions, and daemon ownership are unchanged.

Explorer retains its tree and ignored-file toggle, removes its headings/directory
label/bottom separator, and shows Git colors on filenames, icons, and badges.
Its icon tooltip carries the effective directory and confirmation status; the Git
view retains its directory heading and separators. Git
refresh builds deterministic file/folder lookups, including individual untracked
descendants. Conflicts use `!`, untracked files `U`, and tracked files their status
letters. Project selection now highlights; project/session hierarchy and separate
expansion/selection targets remain intact.

External settings offer System default, VS Code, Cursor, RustRover, Zed, and Custom.
Custom arguments remain individual strings and the absolute path is appended
without shell interpretation. The draft test action uses the native file picker
without saving. Launchers resolve through existing GUI search paths; spawn errors
and unsuccessful exits reach the status bar. Stderr storage is bounded to 4 KiB
and displayed diagnostics to 2,048 characters. Process waiting and pipe draining
run off the GUI/settings workers, without timing out or killing a running editor.

Validation performed on the final behavior:

- `cargo fmt --all --check`, locked workspace build, and warnings-denied Clippy
  with both default and all features passed on macOS. All **73 Rust tests** passed
  on macOS and Linux. New tests cover decoration precedence, deterministic folder
  aggregation, untracked descendants, literal argument/path handling, preset
  round trips, missing/spawn/exit failures, bounded diagnostics, long-running
  launch responsiveness, and migration acknowledgement/retry/persistence.
- `python3 scripts/integration.py` passed on macOS and Linux: original PID on
  reconnect, directory/project identity, hook delivery, dedup/dismissal, legacy
  snapshot compatibility, and no automatic launch after daemon restart.
- The 50-session native smoke passed on macOS and on Linux/X11 under Xvfb at 1×
  and 2×, including Neovim input/save and unchanged original shell PIDs on GUI
  restart. Linux used the repository's `scripts/linux-ci.sh` in an isolated
  `rust:1.97-bookworm` container with read-only source and dedicated build cache.
- macOS `workspace_tabs_smoke.py`, `inline_rename_smoke.py`,
  `editor_lifecycle_smoke.py`, `file_close_smoke.py`, and
  `focus_editor_close_smoke.py` passed. These exercise tab/split ownership,
  selection/close/rename, clean and dirty editor-close behavior, and original
  shell PID preservation. Their pre-existing screenshots were restored afterward.
- `ui_cleanup_smoke.py` passed at normal and narrow widths at both 1× and 2× on
  macOS. It verifies an overflowing eight-tab header with a usable `+`, sidebar
  navigation back to the first tab, Settings independent of the selected tool,
  an edited but unsaved custom-editor draft, and one-time Attention migration
  followed by a user placement change and restart.
- `review_smoke.py --gui` and `legacy_diff_smoke.py` passed on macOS: staged
  and working-tree CodeDiff snapshots remained read-only with Git unchanged,
  native review actions worked at both scales, and a simulated older daemon
  used the built-in renderer with zero unsupported requests. Existing screenshot
  artifacts were restored afterward.
- `external_editor_smoke.py` passed: an isolated controlled launcher received a
  literal argument containing spaces and shell syntax plus the absolute file
  path. Settings opened while it was still running, and its exit status 7 and
  stderr appeared in the GUI. This reproduces the formerly discarded failure
  class; it does not establish the cause of the originally reported user launch.

Captured and inspected the original committed UI (`f1f8555`) from a temporary
source copy and the updated native renderer:

| Capture | Evidence |
| --- | --- |
| Before | [Original macOS UI](screenshots/ui-cleanup/before/macos.png) |
| After, same 50-session fixture | [Updated macOS UI](screenshots/ui-cleanup/macos-50-sessions/native-six-panes.png) |
| macOS 1× | [Explorer](screenshots/ui-cleanup/macos-1x/explorer.png), [editor draft](screenshots/ui-cleanup/macos-1x/editor-settings.png) |
| macOS 2× | [Explorer](screenshots/ui-cleanup/macos-2x/explorer.png), [overflow](screenshots/ui-cleanup/macos-2x/overflow.png) |
| Narrow macOS | [1× editor settings](screenshots/ui-cleanup/macos-narrow-1x/editor-settings.png), [2× overflow](screenshots/ui-cleanup/macos-narrow-2x/overflow.png) |
| Linux X11 | [1× six panes](screenshots/ui-cleanup/linux-x11-1x/native-six-panes.png), [2× six panes](screenshots/ui-cleanup/linux-x11-2x/native-six-panes.png) |
| External failure | [Responsive Settings and exit diagnostic](screenshots/ui-cleanup/external-editor/external-failure.png) |

Limits: these renderer captures and synthetic-input fixtures do not verify physical
window-manager dragging, maximize/minimize/resize interactions, macOS traffic-light
pixels (native chrome is outside the renderer capture), Wayland, or actual native
file-picker selection. Preset mappings are tested, but every installed third-party
editor was not launched.
The first before-capture attempt also timed out; rebuilding the committed source with
`test-support` subsequently produced the before capture successfully. No production
daemon was restarted, user hook configuration changed, package installed, or
release published.

The final passive capture exposed a partially painted frame. Test-support now
requests screenshots after UI layout, skips discarded passes, and filters real
desktop keyboard/clipboard/pointer input out of isolated fixtures. Two focused
regressions cover final-pass capture and desktop-input isolation; the corrected
50-session capture above was inspected and its restart/PID assertions passed.
Concurrent macOS suite runs intermittently timed out in the existing filesystem-watch
test; standalone workspace runs passed. Native fixtures and the Rust suite should
be run separately on this desktop.

## Rust tooling, native media, worktrees, and controls — 2026-09-09

The follow-up review is implemented. Project-owned Python automation has been
replaced by `crates/xtask`; the old-to-new command mapping is in
[`scripts/README.md`](../scripts/README.md). The application, daemon, hook CLI,
package task, integration/load runners, native fixtures and native-input drivers
are Rust. Existing native dependencies (SQLite, Neovim/CodeDiff, OS APIs) remain.
No Swift source, Electron, Chromium, or webview was added to the application.
The external browser used below is a disposable test dependency, not bundled code.

Changes and compatibility:

- Image clicks open GUI-owned preview tabs. `image`, egui and resvg handle decoding,
  rendering, zoom/pan and SVG rasterization. Files are limited to 32 MiB, raster
  previews to 16 megapixels, and cached textures to 128 MiB. Decode work runs on a
  bounded worker queue; stale generations and closed views discard late results.
  SVG embedded raster images share a pixel budget; external/unsupported references
  produce an explicit error. Animated formats show their first frame. Preview,
  restart, close, corrupt-image handling and explicit text opening allocate no
  editor except when text opening is explicitly selected.
- Version 3 is used only for layouts containing the new Image tab type. Version 2
  and legacy layouts still load; unknown versions are not overwritten. Daemon
  schema and protocol versions remain unchanged.
- The daemon's duplicate Alacritty screen/parser has been removed. `vt100` provides
  the screen and callback API for cursor/device/color replies and OSC 9/777/99
  title/body notifications. Primary DA is VT420+color (`?64;1;2;6;22c`), not VT102
  (`?6c`). DECRQM (`CSI ? … $ p`) reports alt-screen and mouse modes as set/reset.
  OSC 4 palette queries return distinct ANSI colors. The GUI still uses its
  Alacritty-backed widget.
  Notification payloads/queues are bounded and do not create or transition agents.
  Terminal messages are separate from authenticated hook lifecycle events;
  historical replay emits neither notifications nor query replies.
- Explicit worktree CLI operations delegate to Git. HEAD resolves in the selected
  source checkout, not accidentally in the main worktree. A small registry links
  checkouts to projects. Removal is serialized against session creation, rejects
  live sessions, relies on Git's dirty/locked protections, and keeps branch refs
  and session history.
- The private `gui.sock` endpoint enables explicit tab, split, focus, file and
  window operations without changing PTY ownership. Both native socket servers
  clear inherited nonblocking mode before reading frames (required on macOS).
  Repeated ShowSession requests focus the existing view rather than duplicate it.
  New daemon operations are capability gated; old-daemon fallback remains intact.
- Metadata uses Git, optional gh, sysinfo and lsof. PR data is opt-in and cached;
  port discovery is restricted to the session PID/start time and descendants.
  External-browser commands use a local CDP page endpoint through tungstenite.
  Navigation, HTML/CSS snapshots, literal selector/text actions and PNG capture
  are explicit commands; the application does not launch an embedded browser.

Evidence recorded in this run:

- Formatting and warnings-denied workspace Clippy passed. **92 Rust tests** passed
  on macOS with native event access. Model tests now inject worker responses rather
  than start unrelated config watchers; the dedicated filesystem-watch regression
  still exercises actual notifications. macOS FSEvents is not reliably delivered
  inside the coding sandbox, so its native test run used normal host event access.
- `xtask integration` passed: real PTYs, reconnect PID preservation, project/cwd
  identity, hook delivery/dedup/dismissal, blocked-input Stop responsiveness,
  conditional and legacy snapshots, and no relaunch after daemon restart.
  Additional CLI fixtures passed worktree registration/removal guards, branch
  preservation, send/read-screen, OSC/CLI notifications and mocked gh PR metadata.
- Ported macOS fixtures passed smoke (50 sessions), workspace tabs, inline rename,
  editor lifecycle, clean/dirty file close, focus/close, UI cleanup, external editor,
  images, CLI control and terminal actions. CodeDiff reviews passed; the legacy
  proxy initially exposed inherited nonblocking socket mode and passed after that
  transport fix. Original shell PIDs remained unchanged.
- Linux/X11 under Xvfb/Openbox passed 1×/2× smoke and image fixtures, both narrow
  UI-cleanup scales, and focused workspace/editor/rename/review/control fixtures.
  The native input driver verified header dragging, edge resizing, maximize and
  restore, minimize and restore, file selection/cancel, native folder selection,
  and GUI close with the original shell still running. The resize check exposed
  a window-manager pointer handoff issue: consumed mouse-up left egui dragging;
  the handoff now clears that state and places edge hit regions above panels.
- Headless Weston/Wayland passed 1×/2× smoke, image and narrow UI-cleanup fixtures,
  plus CLI GUI-control tests. This establishes Wayland rendering/PTY/input-fixture
  behavior, not every physical compositor-specific window-management gesture.
- A fresh headless external Chromium profile and a local HTTP fixture passed live
  browser navigation, HTML/CSS capture, fill/click with injection-like literal text,
  evaluation and screenshot. No existing browser profile or authenticated site
  was used. PR discovery used a Rust gh fixture; no live PR/provider claim is made.
- The Rust conditional load task passed a short 50-session transport workload and
  produced a JSON report; its comparison task read the report successfully. These
  numbers are not GUI FPS or a before/after terminal-performance benchmark.

Representative captures:

| Behavior | Capture |
| --- | --- |
| Native PNG preview | [macOS preview](screenshots/reuse/image-preview-macos.png) |
| Native SVG preview | [macOS SVG](screenshots/reuse/svg-preview-macos.png) |
| Wayland media at 2× | [Wayland preview](screenshots/reuse/image-preview-wayland-2x.png) |
| macOS native window fixture | [macOS window](screenshots/reuse/native-window-macos.png) |
| Linux native window | [X11 window](screenshots/reuse/native-window-x11.png) |
| Native directory chooser | [GTK chooser](screenshots/reuse/native-picker-x11.png) |
| External browser fixture | [Browser capture](screenshots/reuse/external-browser.png) |

The older validation sections above intentionally retain their historical Python
command names. Current commands are all in the Rust task mapping. No live daemon
was replaced or user hook configuration modified during these isolated checks.

Additional task verification: the Rust command-count runner passed visible/hidden
GUI measurements and ancestry-helper counting. Its log writer now locks and writes
complete records, preventing concurrent helpers from interleaving JSON. Captures
are removed before each fixture and must be freshly produced, so stale files cannot
satisfy validation. The native macOS driver ultimately passed drag, resize, maximize/restore,
minimize/restore, file/folder selection, cancellation and native close while
retaining the original PTY. Its high-DPI conversion uses egui/native scale ratios;
native gestures go through WindowServer and native minimize/close use accessibility
buttons. The fixture filters auxiliary windows and accepts its always-on-top layer.
It uses a non-executing, non-echoing PTY during foreground native-input validation.
Linux native file/folder selection and cancellation are also verified.

The Rust `package --debug` task produced an isolated development `.app`;
`codesign --verify --deep --strict` passed. The packaged GUI contains no
test-support diagnostic code. This was a local ad-hoc-signed artifact only.
A focused SVG regression also passed for a bounded embedded PNG and rejected
external image references; resvg's raster-image feature is explicitly enabled.

Final native runs were serialized on macOS: overlapping fixture windows could
stall initial AppKit rendering. The successful standalone run produced a fresh
capture and verified every native window/picker assertion. No physical-input
coverage on other macOS versions or Wayland compositors is implied.

### Click-positioned dialogs (2026-09-10)

App-owned egui dialogs now open eight logical points from the initiating click,
constrained by egui to the content viewport. They keep their position when the
pointer moves and use a fresh origin on reopening. Asynchronous editor-close
checks retain the initiating position. Native OS file pickers are unaffected.
The initial sizing passes temporarily disable window dragging because egui 0.36
otherwise restores the old title-bar position over `current_pos`; normal dragging
resumes after placement. No daemon ownership or session lifecycle changed.

Validation: 56 GUI unit tests passed, including new reopen/stability and delayed
editor-close/bounds regressions. App and xtask Clippy passed with warnings denied;
formatting and locked offline workspace binary/example build passed. macOS native
`file-close` and normal-size `workspace-tabs` passed, preserving fixture shell PIDs.
The dedicated `popup` fixture passed at narrow 2x scale. Screenshots were inspected:
[normal](screenshots/popups/normal.png), [narrow 2x](screenshots/popups/narrow-2x.png).

The broader narrow-2x workspace-tabs fixture timed out before the popup check:
its inactive source.rs tab close target was clipped by horizontal overflow.
This supports plan-2.md's request for visible tab scroll arrows; the arrow proposal
was reviewed, not implemented in this popup change. Linux desktop behavior was not
rerun for this change. No installed app or running user daemon was replaced.

### Tab overflow and global History (2026-09-10)

Added left/right overflow arrows using egui ScrollArea state; they scroll 80% of
the visible strip and disable at the ends. Active-tab reveal and wheel scrolling
remain available. Project lists and their counts now exclude editor sessions and
ended sessions. A History icon beside Git opens all ended sessions grouped by
project, using the existing session actions and saved-output view. Its selection
persists in UI preferences; old per-project expansion data is retained but unused.
No sessions or history records are deleted by this navigation change.

GUI tests passed (56 existing tests plus the new project/editor/global-scope
rendering regression). Formatting, app/xtask Clippy with warnings denied, and the
locked offline workspace binary/example build passed. The macOS narrow 2x
workspace-tabs fixture now uses both arrows and passes the previously clipped
editor-close check, tab selection, split ownership, GUI restart, and original
shell PID checks. Screenshots inspected:
[arrows and editor-free projects](screenshots/navigation/tab-arrows-2x.png),
[global History](screenshots/navigation/global-history.png).
Linux desktop checks were not rerun; the installed app and user daemon were not
replaced.
The macOS terminal-actions fixture also passed, including persisted global History
selection, Git file opening, terminal context actions, and shell PID preservation.

### Wheel scrolling, scrollbar styling, and collapsible History (2026-09-10)

Vertical wheel input over an overflowing tab strip now scrolls horizontally;
horizontal trackpad input is preserved and modifier-based zoom is not remapped.
App-owned egui scroll areas share slim overlay handles (4-point resting width,
8-point interaction width), subdued opacity, and minimal tracks. OS file pickers
and terminal applications' own text UI remain controlled by those applications.
History projects have clickable chevrons and counts with independent persisted
expansion, reusing the existing preference map.

Passed: locked offline workspace binary/example build, app/xtask Clippy with
warnings denied, formatting, and the project/global-History rendering regression.
macOS native workspace-tabs passed at narrow 2x using vertical wheel events to
reveal both tabs, with selection/split/editor-close and shell PID checks. Native
terminal-actions passed with collapse and expansion checked across GUI restarts.
The 50-session native smoke fixture passed and its scrollbar screenshot was
inspected, along with collapsed History. Linux was not rerun. No user daemon or
installed application was replaced. Icon candidates in ../docs/icon-options are
preview-only, sourced from official repositories with original licenses retained.

### Close buttons on terminal panes (2026-09-10)

Every terminal pane now exposes the existing caption X, with a generic Close pane
tooltip. The existing close-session flow still offers Keep running / Terminate /
Cancel; editor close retains its existing unsaved-buffer checks. Inline renaming
reserves space for the close target.

Formatting, app/xtask Clippy with warnings denied, and the locked offline workspace
binary/example build passed. The macOS `pane-close` native fixture passed: the X
opens confirmation, Keep running removes only the chosen pane, and all original
shell PIDs survive both GUI restarts and pane removal. The confirmation screenshot
was inspected and saved at screenshots/pane-close/confirmation.png. Linux desktop
checks were not rerun; installed application and user daemon remain untouched.


### Maintenance extraction, runtime panic audit, and locked worktrees (2026-09-10)

Moved rendering into `settings_ui`, `sidebar_ui`, `dialogs_ui`, and `workspace_ui`.
`App` retains state, asynchronous updates, lifecycle handlers and startup; the
`workspace` module retains layout models. Rendering method bodies, widget IDs,
action ordering and originating project/tab handling are preserved. Native window
gesture helpers remain beside the application entry point.

The [runtime audit](PANIC_AUDIT.md) reproduced two GUI crashes from malformed saved
layouts: an out-of-range focused node and a missing main surface. Loading now
rejects those layouts through the existing status/read-only preservation path.
Regressions first failed with actual out-of-bounds panics, then passed with the
handling; the app test also checks that no SaveLayout request overwrites the
original JSON. Legacy and version-2/3 layout handling is covered. No daemon panic
was demonstrated; the audit records retained assertions and poisoning risks.

Passed on the local macOS desktop:

- Initial locked all-feature workspace baseline: 95 tests, including 57 app tests.
  App tests ran after each extraction. Settings/sidebar sandbox runs each passed
  56 tests but timed out waiting for filesystem watcher events; the sidebar rerun
  with native access passed all 57, as did the dialog and workspace stages.
- `cargo fmt --all --check` and `git diff --check`.
- `cargo clippy --workspace --all-targets --all-features -- -D warnings`.
- `cargo test --workspace --all-features --locked`: 99 tests passed (60 app,
  21 core, 11 daemon, 3 hook, 4 integrations). The final strengthened no-write
  assertion was also rerun independently and passed.
- `cargo build --workspace --bins --examples --features terminator/test-support --locked`.
- `cargo xtask integration`: real PTYs, original-PID reconnect, lifecycle/hooks,
  restart without session relaunch, CLI send/read, metadata and worktree checks.
  The new clean/no-live-session lock refusal retains tracked content, Git
  registration and lock, branch commit and the false application removal marker;
  a subsequent state request succeeds. Unlock/removal then succeeds and retains
  the branch commit. The core helper regression independently covers the same
  lock/unlock preservation boundary.
- `cargo xtask gui all --output /tmp/terminator-maintenance-after`: all 13 cases
  passed serially (smoke with 50 sessions, workspace-tabs, inline-rename,
  editor-lifecycle, file-close, focus-editor-close, ui-cleanup, external-editor,
  images, control, terminal-actions, reviews, legacy-diff).
- `cargo xtask gui ui-cleanup --output /tmp/terminator-maintenance-2x --scale 2`.

Before extraction, the original test-support binary ran ui-cleanup at 1x with
captures under `/tmp/terminator-maintenance-before`. After extraction, the
[Explorer/sidebar](screenshots/maintenance/explorer.png),
[settings](screenshots/maintenance/editor-settings.png), and
[workspace overflow](screenshots/maintenance/overflow.png) PNGs were visually
inspected and each was byte-for-byte identical to its pre-refactor counterpart.
The [2x settings capture](screenshots/maintenance/editor-settings-2x.png) was also
inspected. These are representative captures, not a claim that every temporal
frame is pixel-identical.

The first sandboxed native invocation could not start its isolated daemon
(`Operation not permitted`); the native suite passed with the required local
execution permission. All daemon/GUI/hook fixtures used temporary state, without
changing user hook configurations, installed binaries or live user sessions.
Linux/X11/Wayland, native OS notification permissions/actions, window-controls
and live-provider checks were not run in this macOS maintenance pass. Packaging,
installation, publishing, tagging and daemon replacement were not performed.
Historical evidence above and the former-command mapping in scripts/README.md
are retained; current CodeDiff instructions use cargo xtask.

### Review fixes: worktree use, large snapshots, attachments and editors (2026-09-10)

The preceding review reproduced four failures against isolated daemons: removing
another project's live cwd, exceeding the snapshot frame limit with 130 valid
64 KiB notification details, continuing to accept input after an attachment's
output writer timed out, and passing Neovim arguments to macOS Nano/Pico.

The fixes retain daemon PTY ownership and the database/layout formats. Worktree
removal checks recorded paths and current directories of session processes and
descendants, including symlink aliases; uncertain process inspection refuses the
operation. Snapshot chunking is opt-in on the existing envelope, leaves each
frame below 8 MiB and retains every pending detail. Legacy clients receive the
ordinary frame or an explicit size/update error. Attachment cleanup shuts down
both directions on errors. Terminal editors receive supported arguments and an
absolute file operand; embedded Neovim keeps its RPC/configuration behavior.

Passed locally on macOS:

- `cargo test --workspace --all-features --locked --offline`: 103 tests (60 app,
  24 core, 12 daemon, 3 hook, 4 integrations). The 24 core tests passed again after
  the final response-error wording adjustment.
- `cargo fmt --all --check`, `git diff --check`, and
  `cargo clippy --workspace --all-targets --all-features --locked --offline -- -D warnings`.
- `cargo build --workspace --bins --examples --features terminator/test-support --locked --offline`.
- `cargo xtask integration`: existing PTY/auth/hook/recovery/CLI coverage plus
  rejection for recorded cwd, an unreported shell `cd` through a symlink, and a
  descendant's different cwd. Refusals preserve files and registry; an unrelated
  live shell remains running through successful unlocked removal. Dirty/locked
  refusal and branch preservation still pass.
- The same integration command transfers a snapshot over 8 MiB, preserves all
  130 pending notifications and full details through daemon restart, checks
  conditional snapshots and the legacy error, verifies EOF and rejected input
  after a stalled output writer, and reattaches the original shell PID. Temporary
  Nano/Pico/custom-editor executables assert the exact file and position operands.
- Serial macOS native `editor-lifecycle`, `file-close`, `reviews`, and `legacy-diff`
  fixtures passed. Captures are under `/private/tmp/terminator-review-fixes`;
  these were interaction assertions, not a separate visual design review.

Two fixture issues were corrected during validation: interactive macOS sh history
expansion of `$!`, and Darwin rejecting a timeout change after peer shutdown.
The successful run uses `%1` for its sole temporary job and sets socket timeouts
before triggering shutdown.

All integration/native runs used temporary state with local PTY/socket/desktop
permission. Linux/X11/Wayland and live agent providers were not rerun. No user
hooks, installed binaries, live user sessions or running user daemon were changed.

## Red Eye app branding (2026-09-10)

Selected the Red Eye logo for the embedded GUI window icon and macOS/Linux
package icons. `cargo fmt --all --check` and
`cargo check -p terminator -p xtask --locked` passed. Verified the source PNG
matches the selected artwork byte-for-byte, all seven ICNS entries contain PNGs,
and macOS `sips` recognizes the ICNS as 1024×1024. Package creation and native
Dock/desktop appearance were not exercised; running apps and daemons were left
untouched. Linux desktop installations must install the bundled PNG in the icon
theme path or use its absolute path, as described in the branding README.

## Developer ID release signing workflow (2026-09-10)

The manual release workflow now imports the five configured Apple secrets into
a temporary macOS keychain, signs all three executables and the bundle with
hardened runtime and timestamps, requires Accepted notarization, and staples
and validates the ticket before archiving. Gatekeeper assessment must pass.
Credential cleanup runs on failure as well as success. Local packaging is unchanged.

Validation: parsed workflow YAML, checked all eight embedded shell blocks with
`bash -n`, asserted that `workflow_dispatch` remains the only trigger, checked
local `notarytool submit --help` options, and passed `git diff --check`.
No credentials were imported locally and no signing, notarization submission,
GitHub run, or release publication was performed. Apple credential validity,
notarization acceptance, and downloaded-app launch remain unverified until a
manual release and native launch check.

## Left sidebar agent bell (2026-09-14)

- Added a bell bar above Projects with waiting-agent and unread-notification counts. Clicking toggles the left sidebar between Projects and the shared Agents view; the choice persists in UI preferences.
- Passed `cargo fmt --all --check`, `cargo check -p terminator --all-targets --all-features --locked`, and the three `preferences::tests` with all features and the lockfile enforced, including legacy defaults and persistence of the left Agents view.
- The initial locked check was blocked by concurrent dependency edits; an offline check reconciled Cargo.lock with those manifests before the successful locked check.
- Native visual/click behavior was not exercised; no live daemon was restarted.

## Agent terminal wheel scrolling (2026-09-14)

- Fixed wheel routing for applications advertising terminal mouse reporting.
- All 12 vendored egui_term tests passed, including three scrolling regressions.
- `cargo check -p terminator --all-targets --all-features --locked --offline` passed.
- Live agent/native GUI scrolling was not exercised; no running sessions were restarted.
- Formatting and `git diff --check` passed. Final strict Clippy was blocked
  by concurrent clipboard dependency edits requiring a lockfile update; that
  unrelated lockfile was not regenerated for this fix.

### Native agent-bell follow-up (2026-09-14)

- Added `cargo xtask gui agent-sidebar` to the repeatable native suite. It uses an isolated daemon, two real shell PTYs, and synthetic hook events; no live provider account or user daemon is involved.
- Passed at scale 1 and at `--scale 2 --narrow`. Automated clicks verified opening Agents, selecting an agent in another project, returning to Projects, and retaining the sidebar choice across GUI restarts. Snapshot assertions verified waiting/unread counts and a waiting-to-running update delivered while the GUI was open. Original shell PIDs survived all GUI launches.
- Inspected screenshots and fixed a black-on-dark bell caused by SVG `currentColor`; the icon now uses the existing white-source tint convention. Final captures: `/tmp/terminator-agent-sidebar-validation/agent-sidebar/` and `/tmp/terminator-agent-sidebar-retina/agent-sidebar/`.
- Passed the workspace binaries/examples test-support build, all 82 app tests (`cargo test -p terminator --all-features --locked`), formatting, and strict Clippy for app/xtask across all targets/features.
- Native fixtures required execution outside the filesystem sandbox for local daemon sockets/PTYs. Live provider hook delivery and Linux rendering were not tested.

## Terminal separator focus flash (2026-09-14)

- All 13 vendored egui_term tests passed, including a headless focus regression for Tab, Shift+Tab, arrows, Escape, and repeated presses.
- `cargo check -p terminator --all-targets --all-features --locked --offline` passed.
- Vendored formatting and `git diff --check` passed.
- Live native rendering was not exercised; no running daemon or sessions were restarted.


## 2026-09-14 — Installation, daemon health, DMG layout and history bursts

Implemented a macOS installation preflight before state creation/daemon startup,
app-owned native startup alerts, executable-access checks and 0755 package modes.
Authenticated snapshots refresh optional daemon path/helper-health metadata before
conditional-cache checks. Capability-gated retirement now also covers idle
same-version daemons with broken or unreported helper health; live, unknown/newer
and unsupported daemons remain protected. A new daemon discards stale runtime
warnings while preserving per-session history-loss flags.

The bounded history queue now waits for capacity without holding parser/state
locks rather than dropping output. Disconnected workers and storage-write errors
have distinct loss messages. Slow storage can apply backpressure to noisy PTYs.

Evidence on local macOS:

- `cargo test --workspace --all-features --locked`: 138 unit tests passed. The
  initial sandbox run could not create Unix sockets or receive filesystem-watch
  events; the complete run passed outside that sandbox using isolated fixtures.
- `cargo clippy --workspace --all-targets --all-features --locked -- -D warnings`,
  formatting and whitespace checks passed. Release workflow YAML parsed locally.
- `cargo xtask integration`: real PTY saved all 6,291,456 payload bytes without
  truncation. An isolated copied daemon detected helper chmod/removal, invalidated
  the conditional snapshot, preserved the live session PID and rejected idle
  shutdown until the session ended. Existing shutdown-race (8 runs), reconnect,
  snapshots, hooks, worktree and terminal-editor checks also passed.
- `cargo xtask gui updates --output /tmp/terminator-install-validation/updates`:
  native GUI replacement preserved shells, unsaved editor state, layouts and
  session identities. The fixture now models a user Applications directory in
  its isolated home rather than bypassing installation checks.
- Local ad-hoc `cargo xtask package --debug` and `cargo xtask dmg` completed.
  The mounted DMG had `.DS_Store`, its rendered background and the Applications
  symlink; every bundled executable was 0755 and strict deep signature checking
  passed. Finder was visually inspected at 640 × 440; screenshot:
  `/tmp/terminator-install-validation/dmg-finder.png`.
- The isolated non-installed bundle launch exited successfully without creating
  its configured data directory. A screenshot of the startup alert itself was
  not retained; the launch-location decision is covered by unit tests.

Final local package/DMG: `/tmp/terminator-install-validation/final/`.
Unit log: `/tmp/terminator-install-validation/unit-tests.log`.
The original 20-second generic command deadline was too short for DMG creation;
its dedicated task now allows five minutes and successfully completed. The first
attempt's temporary mount was detached before retrying.

No existing user daemon was restarted or terminated. No signing credentials,
privacy settings, installation in Applications, hosted CI, universal release,
Developer ID signing/notarization or publication were changed or verified by
these local checks. The validation package is a local development build.


## Pending-change review fixes (2026-09-14)

Inline attention selection no longer suppresses terminal keyboard focus. A
notification outside the visible inbox scope still opens its detail window.
Resolved notices remain available below unresolved events and are excluded from
the waiting count. Inbox buttons wrap at narrow sidebar widths. The unsaved-close
bar measures its content, with the message above wrapping actions so long errors
cannot push Save, Discard or Cancel beyond the pane.

Validation: all 174 workspace tests passed (117 app tests), including five new
regressions for focus/modal scope, resolved waiting counts and ordering, and
button containment at 170/220/320/640 px. Formatting, diff whitespace checks and
strict workspace Clippy passed. Socket/watcher tests required execution outside
the sandbox; the inherited TERMINATOR_SESSION_ID was removed for the test run.
The test-support build passed. Native `file-close` and `agent-sidebar --narrow`
fixtures passed in isolated data directories; captures of the close bar and
wrapped inbox actions were inspected. Captures are under
`/tmp/terminator-review-file-close/file-close` and
`/tmp/terminator-review-agents/agent-sidebar` for this run (temporary artifacts).
No live daemon sessions or provider hooks were changed.

The icon generator now reads `red-eye-source.png` from its own branding directory
and uses a unique temporary iconset. Running an isolated copy with only the script
and source artwork reproduced all three shipped icons byte-for-byte. Apple's
image conversion services required execution outside the sandbox. No release or
package was published.

## Interactive terminal colors (2026-09-14)

PTY creation now matches Orca's color-environment cleanup: remove `NO_COLOR`
unconditionally, and remove `FORCE_COLOR` / `CLICOLOR` only when exactly `0`.
This applies to shells, editors, and reviews before spawning; shell startup files
can still set user preferences. Other environment values remain intact.

Validation: all 19 daemon tests passed, including two regressions covering
suppression removal and preservation of other preferences. Daemon build, strict
all-target/all-feature daemon Clippy, formatting, and diff whitespace checks
passed. The installed live daemon was not replaced or restarted; existing
sessions and native agent rendering were not changed or revalidated.

## Pre-commit review menus and Hebrew glyphs (2026-09-14)

Git row menus now put the matching review first: Working tree diff for Changes
and Untracked, Staged diff for Staged Changes. Conflicts offer editor actions
instead of unsupported two-way reviews. Opening a file still opens its editor.
No staging or commit is required to review working-tree changes.

A new font coverage regression failed on Hebrew aleph (U+05D0) with the old
terminal font stack. Bundled, unmodified Noto Sans Hebrew now supplies Hebrew
letters to normal/bold terminal and UI families; its OFL and source/hash are
recorded with the font assets. The test now passes for all 27 Hebrew letters
across all four families. This fixes missing glyphs, not bidirectional terminal
layout; the native terminal still paints characters in application cell order.

Validation: all 120 app tests passed, including pre-commit/partially-staged menu
routing and Hebrew coverage. Workspace test-support build, strict workspace
Clippy, formatting, and diff whitespace checks passed. The isolated native
`reviews` fixture passed after sandbox PTY startup required elevated execution:
staged/working snapshots remained read-only, the native Working tree diff menu
opened an untracked file, and review close preserved the fixture shell. Hebrew
glyphs were visually inspected in `/tmp/terminator-hebrew-git-review/reviews/review.png`.
Actual Hebrew keyboard-layout input and provider-specific behavior were not
exercised. No installed application or live daemon was replaced.

## Orca-style context menus (2026-09-14)

Right-click menus, pane/sidebar dropdowns, and the terminal hover action popup
now use Orca's dark menu tokens from `ui/context-menu.tsx` and `.dark` in
`src/renderer/src/assets/main.css`: fill `#0a0a0a`, text `#fafafa`, muted
`#a1a1a1`, hover/border white/14, 11px corners, 12px labels. App chrome and
Settings windows keep the existing grey theme.

Validation: all 125 app tests passed, including `menu_style_matches_orca_dark_tokens`
and `context_menu_paints_orca_fill_and_text`. Strict terminator Clippy and
formatting passed. Native right-click appearance was not re-captured; no
installed application or live daemon was replaced.


## 2026-09-14: Idle upgrades and compact agent cards

- The GUI now attempts the existing safe installation repair when an eligible
  daemon becomes idle, once per generation. Live sessions and active GUI exit
  checkpoints prevent automatic repair; manual retry remains available.
- macOS release packaging defaults to hourly update checks. Agent cards show
  status and a truncated session label without response summaries/details.
- `cargo test -p terminator --bin terminator --locked`: 111 passed, including
  automatic-upgrade idle/exit guards and failure retry suppression.
- `cargo fmt --all --check` and `git diff --check` passed.
- Native visual rendering, real-PTY upgrade continuity, signed updater delivery,
  and installed user preferences were not exercised. No installation or live
  daemon was changed.

## 2026-09-14: App-owned one-minute Sparkle polling

Supersedes the hourly packaging interval above. Terminator follows AppDock's
immediate/60-second information-probe schedule and disables Sparkle's separate
timer after migrating the existing automatic-check preference. Active Sparkle
sessions and GUI exit suspend polling. A successful probe enters Sparkle's normal
background update flow once per discovered version per launch, preserving its
background-download preference and manual check controls.

- `cargo test -p terminator --bin terminator --locked`: 113 passed, including
  immediate/minute scheduling, busy/in-flight suppression, sleep without bursts,
  failed-probe suppression, disable handling, and once-per-version offers.
  The sandbox run had eight socket/watcher failures; the same full suite passed
  outside the sandbox with isolated test fixtures.
- `cargo clippy -p terminator -p xtask --all-targets --all-features --locked -- -D warnings`,
  `cargo fmt --all --check`, and `git diff --check` passed.
- Sparkle selectors were checked against its public SPUUpdater API documentation.
  Native delegate delivery, installed preference migration, signed feed delivery,
  download/install behavior, and live minute timing were not exercised. No user
  defaults, installed app, production feed, or live daemon was changed by validation.

## 2026-09-15: Scrolling, local DMGs, access recovery, idle close and launch kit

Implementation is local and separate from the running installation. Existing dirty
backlog changes/task deletions and concurrent appearance/external-editor edits were
preserved. No user agent configuration, installed application, or live daemon was
replaced; no provider, Store submission, release, or Product Hunt post was launched.

### Automated and native evidence

- Workspace tests passed: 133 app, 28 core, 19 daemon, 5 hook, 6 integrations and
  3 xtask tests (194 total). Run with `env -u TERMINATOR_SESSION_ID cargo test
  --workspace --all-features --locked --offline` outside the filesystem/socket
  sandbox. Strict workspace/all-target/all-feature Clippy and formatting passed.
- Separate vendored terminal suite: 15 passed, including mouse-report routing,
  fractional points/lines, viewport page units, Shift bypass under alternate-scroll
  modes, and retained-history anchoring during new output. Temporary standalone
  build products were kept outside the repository.
- `cargo xtask integration` passed functional transport, conditional snapshots,
  hook delivery, same-PID reconnect, restart-without-launch, worktree protections,
  explicit shutdown cleanup, eight creation/shutdown races, 6 MiB lossless history,
  stable helper removal/replacement, large snapshots and stalled attachment cleanup.
  Its large-input check exposed and verified the fix for holding the close lock
  during a blocking PTY write. Input admission/in-flight bookkeeping now excludes
  idle closure while blocking writes remain outside the shared lock. Fixture
  processes also clear inherited live session IDs/tokens.
- `cargo xtask idle-close` passed zsh and bash initial/completed prompts, waiting
  builtins, foreground commands, background/stopped jobs, partial input, active
  agent state, all-target preflight, and stale generations. Unsupported sh retained
  confirmation. Fish was not installed and was explicitly skipped.
- Native `scrolling` passed at scales 1 and 2. Final metadata-only evidence is
  `target/validation/native/scrolling/scroll-evidence.log`; the unfocused pane moved
  0 → 5 → 7 → 0 while the focused pane stayed at zero. New sample output arrived
  before the explicit downward scroll. Modes were 163969; captured build was 0.20.0.
  These synthetic wheel events are not physical trackpad or live Codex proof.
- Native `folder-access` passed: one successful cached entry survived a real Unix
  PermissionDenied refresh, permissions were restored, Retry was exercised, the
  file stayed intact and its shell PID stayed live. See
  `target/validation/native/folder-access/access-evidence.log` and `recovered.png`.
  This is temporary-directory chmod revocation, not a macOS TCC-policy test.
  The existing 1,000-entry bound is now an explicit incomplete-listing error rather
  than silently returning a truncated successful listing. First-run dismissal,
  loaded inventory/hidden projects, forced same-path retry and stale results have
  focused unit coverage; existing picker-cancellation coverage still passes.
- Native `idle-close` passed: the real pane button closed a verified idle zsh pane
  without confirmation while another pane remained blocked in a shell builtin.
  Native `agent-sidebar`, `markdown`, `launch`, and `smoke --sessions 50 --seconds 5`
  also passed. Captures live under `target/validation/native/`.
- Background screenshot fixtures previously raised always-on-top windows while
  filtering physical input, which could make scrolling in an obscured working
  window appear stuck. They now start inactive, behind ordinary windows, with
  mouse pass-through for synthetic input. Scrolling and later native captures
  passed with that behavior. No fixture processes remained in the process check.

### Packaging and launch artifacts

- Two consecutive plain `cargo xtask local-dmg` builds succeeded. Build/package/DMG
  seconds were 1.63/0.90/6.65 and 0.18/0.82/5.64; the second reused compilation.
  The final plain artifact is `target/local-dmg/build-eF5Tbk/Terminator.dmg`.
- Styled packaging used an existing temporary create-dmg 1.3.0 checkout, without
  system installation: build/package/DMG 0.18/0.83/25.24 seconds. Artifact:
  `target/local-dmg/build-15rSgH/Terminator.dmg`. Missing create-dmg reports an explicit
  prerequisite error. Earlier plain and styled builds also used an output path
  containing spaces under `/private/tmp/terminator local dmg/`.
- Both final images passed hdiutil verification and were mounted read-only for
  inspection, then detached. Each contained the Applications symlink, all three
  executable components with 0755 permissions, resources/licenses, privacy usage
  descriptions and a valid ad-hoc signature. The styled image contained its Finder
  layout and background. `target/validation/local-dmg-inspection.json` records this.
- An intentionally invalid build number failed packaging with `--timings` enabled.
  Temporary output directories were removed, previous artifact hashes were
  unchanged and a Cargo HTML timing report was produced. No installation occurred.
- `docs/MAC_APP_STORE_FEASIBILITY.md` separates current Apple requirements, source
  gaps and review questions; its roadmap is a proposal, not a submitted prototype.
- `launch/product-hunt/` contains a 50-character tagline, 227-character description,
  maker comment, three suggested topics, FAQ/checklist, 240×240 thumbnail and four
  1270×760 gallery images. Native sample projects are atlas-web/atlas-api. The
  attention event is explicitly synthetic; no agent provider was used. Source and
  download links returned HTTP 200, with latest download resolving to v0.20.0.
  Copy/dimensions/provenance are in `launch/product-hunt/validation.json`.

### Runtime gates still open

Installed Codex is 0.154.0; its help and the current official CLI documentation
confirm `--no-alt-screen` as a per-launch override. No user Codex configuration was
changed. Actual retained Codex conversation navigation in both modes remains open:
repository instructions keep agent launches user-driven, and synthetic tests alone
do not close that issue. Record GUI build, focus, modes, offsets and delivery counts
without private message text when performing that check.

Physical trackpad momentum/overlays, real TCC revocation/reselection and separate
GUI-versus-shell/editor access, fish runtime, and Linux runtime remain unverified.
The launch kit is prepared for review; posting and claims about the downloadable
release's installation/signing still require the posting checklist. A rebuilt GUI
or DMG has not replaced the running daemon; old daemons retain close confirmation.

## 2026-09-15: User-approved live Codex history verification

This follow-up supersedes the unverified live-Codex gate above. The user explicitly
approved launching disposable Codex sessions. Tests used only fresh conversations
requesting numbered public TSAMPLE/TUPDATE lines, with tools forbidden by the prompt,
read-only sandboxing and hooks disabled for those invocations. No stored conversation
was resumed. The saved configuration predates the test fixture and contains no new
temporary trust entries. Disposable projects were under the already-trusted repository's
ignored target directory; saved trust configuration was not edited.

Installed Codex 0.154.0 passed **both normal launch and `--no-alt-screen`** against the
current 0.20.0 GUI/daemon build:

- A focused pane reached earlier transcript lines and returned to line 160.
- An unfocused, hovered pane reached earlier lines while typing focus stayed in
  the other pane, then returned to recent output.
- Lines 104–135 remained unchanged in the visible history while the second real
  model response streamed; later downward scrolling reached update line 100.
- Closing/reopening the GUI preserved the daemon-owned sessions. Scrolling after
  reconnect reached the earlier first conversation, not only the latest update.
- The routing mode mask is now identical before/after reconnect (166033 in both
  cases). Both tested invocations used inline terminal history in this environment;
  application-mouse and alternate-screen routing retain separate unit coverage.

Evidence: `target/validation/native/codex-live/summary.json`, `normal-evidence.json`,
`no-alt-screen-evidence.json`, and the corresponding `*-focused-evidence.json` files.
They contain mode/focus/offset metadata and public line numbers, not private message
bodies. Screenshots and logs in that ignored directory belong only to these public
fixtures. Physical trackpad input, TCC behavior, fish and Linux remain separate gates.

### Fix found by the live check

The daemon's vt100 snapshot did not preserve DEC focus-reporting mode 1004, and did
not track explicit alternate-scroll mode 1007. Runtime callbacks now retain these
bounded mode settings and append them to attachment snapshots. The same parser is
fed in order around terminal resets so RIS clears extension state, including across
byte chunks. Regression tests cover set/reset, combined parameters, mode queries,
replay and terminal reset ordering. Live reconnect subsequently retained mode 166033
instead of losing focus reporting and falling to 163985.

Long-running background fixtures also exposed eframe's normal occlusion behavior:
logic and IPC continue, but covered windows stop UI rendering. A compile-time
`test-support` extension plus explicit fixture environment flags now enables UI
passes while occluded. Test windows remain inactive, behind normal windows and
click-through. Normal packaging does not enable that feature. Control connections
also preserve the GUI's PTY dimensions, and Codex prompt submission uses bracketed
paste followed by a separate Enter event.

Validation after the parser fix: **196 workspace tests passed** (133 app, 28 core,
21 daemon, 5 hook, 6 integrations, 3 xtask); strict Clippy and formatting passed.
The full real-PTY integration suite also passed, including 6 MiB history bursts,
mode/screen snapshots, stalled attachments, helper lifetime and shutdown races.

### Final post-live builds

The native scrolling (scales 1/2), idle-pane close, folder-access recovery and
50-session smoke fixtures all passed again with occluded rendering enabled for
background fixtures. Final formatting and strict Clippy checks passed.

Rebuilt artifacts containing the reconnect fix:

- Plain: `target/local-dmg/build-vbR38L/Terminator.dmg`
  (build/package/DMG: 3.22/0.96/17.97 seconds).
- Styled: `target/local-dmg/build-DZR4Je/Terminator.dmg`
  (build/package/DMG: 0.17/0.87/24.27 seconds).

Both passed image/signature verification and a fresh read-only mounted-content
inspection; mounts were detached afterward. Inspection evidence is
`target/validation/local-dmg-live-verified.json`. A final process check found no
fixture GUIs/daemons; the original installed Terminator GUI and daemon remained
running with their original PIDs. No installation or live-daemon replacement was
performed.

## Restart review fixes (2026-09-15)

Restart commands pin the original appearance configuration directory before
setting the service data directory. Detached helper stderr is drained to
`restart.log`; EOF notifies a surviving GUI to clear its restart guard and
report the failed attempt. Unrelated worker errors do not unlock a pending restart.
Focused GUI restart/installation and hook shutdown tests passed, including an
actual detached failing helper and its preserved config environment. Native
window restart behavior was not re-run for these fixes.

## CI inbox follow-up (2026-09-15)

The Agents inbox now lists in-scope terminal notices with navigation and
capability-gated dismissal, excludes resolved agent notices, and opens resolved
notice details outside the inline inbox. All 251 workspace tests passed with
all features, including the three reported CI regressions. Workspace Clippy,
formatting and diff checks passed. Native desktop rendering and hosted CI were
not rerun.


## Attention, diff selection, and restart recovery (2026-09-15)

- Replaced the expanded attention strip with a bell and pending count. Resolved,
  dismissed, and snoozed agent notices do not contribute to its count. Clicking
  opens a bounded inbox popup. Cards use rounded borders, selection backgrounds,
  and plain-text Markdown previews with visual ellipsis instead of cutting words.
- Git menus expose Native and Neovim reviews independently of the default viewer.
  Explicit Neovim selection retains capability-gated native fallback on older
  services. The native viewer labels its existing split mode “Side by side”.
- Reproduced failed restart in the disposable native installation fixture. The
  helper's stderr was a pipe drained by the exiting GUI; its post-exit status
  write could abort cleanup and leave an empty restart log. It now writes directly
  to disk, with a separate silent stdin socket used only to observe helper exit.
  No helper output depends on a reader in the old GUI. A subprocess regression
  verifies that the helper continues and logs after its parent GUI process exits.
- Restart results persist before relaunch. The reopened GUI reports cleanup errors
  and checks the new generation, daemon path/version, and helper health. Idle
  automatic repair also verifies the replacement. Restart preflight checks all
  three sibling executables. Existing live-session confirmation remains required.
- `cargo test --workspace --all-features --locked`: 256 passed outside the sandbox
  for disposable sockets, processes, PTYs, and watchers. The final application
  diff-routing change also passed all 188 application tests. Workspace build,
  all-target/all-feature Clippy with `-D warnings`, rustfmt, and diff checks passed.
- Native fixtures passed: `agent-sidebar`, `reviews`, `legacy-diff`, and
  `installation`. They verify collapsed/open bell state on Git, navigation and
  resolved counts, explicit Neovim review while Native is the default, native
  side-by-side rendering without allocating a PTY, no unsupported legacy request,
  visible restart errors, successful confirmed restart, and safe idle recovery.
  The sidebar fixture uses explicit manual dismissal to keep its notification
  pending through navigation before testing resolution.
- Inspected native screenshots: [collapsed bell](screenshots/sidebar-recovery-2026-09-15/bell-collapsed.png),
  [popup and cards](screenshots/sidebar-recovery-2026-09-15/bell-popup.png),
  [side-by-side diff](screenshots/sidebar-recovery-2026-09-15/side-by-side.png), and
  [restart error](screenshots/sidebar-recovery-2026-09-15/restart-error.png).
- Validation used disposable state. Existing user edits were preserved; the live
  installation and its daemon sessions were not replaced, restarted, or stopped.


## Pending-change review fixes — 2026-09-15

- Palette and worktree dialogs now suspend terminal input as well as app shortcuts.
  A regression checks that input is restored after each dialog is dismissed.
- Shortcut regressions cover captured function/navigation keys, macOS Control-only
  event consumption, and modifier-order independence for Command+Control.
- An egui pointer-event regression selects Custom, verifies the existing executable
  remains editable, then selects a detected executable and verifies Custom exits.
- Passed `cargo test -p terminator --bin terminator --all-features --locked`
  (212 tests), `cargo clippy -p terminator --all-targets --all-features --locked -- -D warnings`,
  `cargo fmt --all --check`, and `git diff --check`. Tests ran outside the sandbox
  to permit isolated Unix sockets and filesystem watchers.
- These are unit/headless egui checks, not native desktop or real-PTY validation.
  No live GUI or daemon was restarted, and existing pending changes were preserved.

## Follow-up review fixes — 2026-09-15

- Explicit empty shortcut bindings remain disabled; missing bindings still receive
  defaults. Palette file filtering precedes the 40-file result limit.
- Worktree creation now completes through its own worker response after an
  acknowledged add and inventory lookup. The worker canonicalizes the destination;
  failed requests cannot leave pending navigation or terminal creation behind.
- Five focused regressions cover empty bindings, searching beyond the first 40
  files, failed worktree requests, symlink destination lookup, and opening the
  requested project's terminal only when selected in the creation options.
- Passed all 217 application tests with all features outside the sandbox, permitting
  isolated sockets and filesystem watchers. Application all-target/all-feature
  Clippy with `-D warnings`, rustfmt, and `git diff --check` passed.
- These are unit/headless checks, not native GUI or real-daemon worktree validation.
  Existing pending edits were preserved; no live sessions were restarted.

## Compact agent notifications — 2026-09-16

- Agent cards use smaller status/session labels, neutral backgrounds, and arrow,
  moon (10-minute snooze), and dismiss icons with tooltips. Hovering the header
  shows the message and session directory. The sidebar header omits the Agents
  label and centers its bell and count in a compact 28-point row.
- Passed application all-target/all-feature check and Clippy with `-D warnings`,
  rustfmt, and `git diff --check`. Nine existing `click_` tests passed, including
  Go, Snooze, and Dismiss behavior and sidebar row click targets.
- Validation is static/headless; native appearance and hover placement have not
  been visually verified. No live GUI or daemon sessions were restarted.


## Seamless daemon generations — 2026-09-16

Implemented the shared catalog, scoped owner databases/history, authenticated
owner routing, candidate verification/activation, idle retirement, crash
reconciliation, cross-owner worktree safeguards, global history coordination,
and generation diagnostics/recovery. Appearance/navigation locations and
`AGENTS.md` are unchanged. Existing unrelated edits were preserved. All process
and migration checks below used disposable data and fixture processes; no live
user daemon or sessions were restarted.

Passed on local macOS:

- `cargo fmt --all --check`, workspace all-target/all-feature Clippy with
  `-D warnings`, the workspace binary/example test-support build, and
  `git diff --check`.
- `cargo test --workspace --all-features --locked --offline`: 308 tests passed;
  the opt-in real-PTY test is excluded from that count and was run separately.
  Catalog regressions cover ownership, active-only workspace writes, activation
  serialization, freeze rollback, unavailable-owner preservation, interrupted
  migration/retry, incompatible candidates, and explicit redirect versus
  uncertain-response creation handling.
- `cargo test -p terminator --all-features three_generations_preserve --locked
  --offline -- --ignored --nocapture`: passed. Three staged generations of the
  current build preserve shell/editor PIDs, a running job and an unsaved Neovim
  buffer. New sessions use the active owner. Removing the fixture installation
  leaves owner bridges/helpers usable. History, notices, editor save/close and
  input reach old owners. A broken candidate preserves the active generation;
  an unavailable owner keeps ownership; a crashed owner alone becomes interrupted.
  Draining owners retire and historical output remains readable.
- `cargo xtask integration`: passed PTY reconnect, hooks/notifications,
  deduplication, cwd routing, CLI controls, worktree safety, shutdown/relaunch,
  eight creation/idle-shutdown races, 6 MiB history backpressure without truncation,
  stable-helper replacement/removal, oversized snapshots, stalled attachments,
  and terminal-editor argument checks.
- `cargo xtask gui generations --output target/validation/seamless-upgrades-final`:
  passed real initial migration, two-owner diagnostics, unsaved Markdown preview
  from the draining editor, GUI quit/relaunch with original PIDs, the red warning
  counting all three sessions, cancellation, confirmed all-owner cleanup, and
  reopening without rerunning historical sessions. The unsaved file stayed
  unchanged on disk through cancellation and destructive cleanup.

Evidence is under `target/validation/seamless-upgrades-final/`: workspace,
integration and real-PTY logs, plus `generations/generations.json` and five native
captures (`first-migration`, `updated-service-ready`,
`all-owners-restart-warning`, `restart-cancelled`, `after-confirmed-recovery`).
The update-status and warning captures were visually inspected. Sandbox-denied
socket/watcher attempts were rerun successfully outside the sandbox using the
same isolated fixtures.

Boundaries: these fixtures stage multiple generations of this build, not three
released binary versions or a signed Sparkle installation. Linux native behavior,
signed cross-release rollout, prolonged load across many retained generations,
and real provider hook execution across upgrades remain unverified. PID reuse
is handled conservatively as unavailable rather than proof of death. Mixed-owner
idle-close batches retain the existing confirmation flow. Migration retains the
original database/history and its backup for recovery.


### Review fixes — legacy crashes, confirmation scope and failed startup

- A legacy daemon's held lock still blocks migration, including an unresponsive
  service. Once the exclusive legacy lock establishes that it exited, migration
  imports stale running records as interrupted without adopting, signalling or
  rerunning their PIDs. Session IDs/owner identities and original backup records
  are preserved. A new native fixture crashes only its disposable legacy daemon
  and verifies GUI startup/migration succeeds without restarting its shell.
- Restart confirmation captures the active generation and exact live-session IDs
  in the GUI job and passes them as structured JSON to the detached helper.
  Validation rejects added/replacement sessions or a changed generation before
  any GUI-close or stop request. Ended approved sessions are permitted. Legacy
  cleanup also checks its original inventory after the GUI checkpoint instead of
  silently broadening the target set. Regression tests cover the queued job,
  helper argument transport, same-count identity changes, and absence of any
  close/stop request after invalid confirmation. The native fixture creates a new
  session after approval, confirms CLI cleanup refuses, and checks all four PIDs.
- Candidate registration now has a guard before executable spawn. Failed spawn
  and child exit before storage initialization remove only a matching Prepared
  registration under the coordination/owner locks. Active owners and uncertain
  running candidates are preserved. Private failed-candidate files are removed;
  diagnostic logs remain under `failed-candidate-<id>.log`. Real-PTY coverage
  injects an invalid executable and an immediately exiting daemon and verifies
  the active generation, registry count and private-directory count are unchanged.

Passed: formatting, workspace all-target/all-feature Clippy with `-D warnings`,
workspace binary/example build, 315 workspace tests, the separately invoked real
three-generation PTY/Neovim test, `cargo xtask integration`, and both native
`generations` and `installation` suites. The installation suite also exercises
confirmed detached GUI restart and relaunch. Its legacy connection fixture now
keeps a live legacy shell so automatic idle migration cannot remove the socket
under test; the idle-repair fixture follows the automatic migration path.

Evidence: `target/validation/seamless-review-fixes/` contains the test/integration
logs and native captures/reports, including `generations/legacy-crash-recovered.png`
and `installation/restart-relaunch.json`. All tests used isolated processes and
state. Linux native and signed cross-release validation remain outside this local
run; no live user service was restarted and `AGENTS.md` was unchanged.

## 2026-09-17 — Terminal selection and copy

- Widget unit tests cover left-drag host select (including when the app
  requests mouse reports), autoscroll `SelectUpdate`, nonempty clipboard copy,
  and empty Copy (macOS no-op; Linux Ctrl+C interrupt). Wheel reports in mouse
  mode are unchanged.
- Native drag-select in live nvim/Codex and physical clipboard transfer are
  not claimed. `AGENTS.md` unchanged.

## 2026-09-16 — Commit-review fixes

- Added WebKitGTK 4.1 development dependencies to Linux CI, release setup and the
  disposable Linux harness; documented runtime packages. Linux execution was not
  available in this macOS run.
- Browser tabs keep stable pane IDs across navigation and legacy-v6 migration.
  Navigation policy covers links/redirects, committed URLs update persistence and
  external-open targets, and cleanup reconciles all project layouts. Profile IDs
  persist separately per data directory; macOS 12–13 deliberately uses private,
  nonpersistent storage instead of the default WebKit store.
- Player logic runs independently of visible tabs, retains the originating
  project, ignores old-source completion events, and stops when its owning tab
  closes. Radio has per-operation timeouts, not a total response deadline. Saved
  volume is applied before the first source reaches the output sink.
- `cargo fmt --all --check`, `git diff --check`, and
  `cargo clippy --workspace --all-targets --all-features --locked --offline -- -D warnings`
  passed. Test-support workspace binaries/examples built successfully.
- `cargo test --workspace --all-features --locked --offline -- --test-threads=1`:
  351 passed, one existing real-PTY test ignored. Tests require local socket and
  filesystem-watcher access outside the restricted sandbox. An unchanged
  `legacy_exit_recovery_requires_lock_and_preserves_original_records` test
  intermittently failed in a parallel run; the full serial rerun passed.
- Regressions cover background playlist ownership, top-level Player closure,
  radio completion, stale playback events, initial mute, stream lifetime, browser
  navigation policy, stable IDs, and profile isolation. The stream test uses a
  loopback HTTP server; audio tests use an in-memory mixer, not speakers.
- `target/debug/xtask gui browser --output /tmp/terminator-review-native-navigation`
  passed using disposable state and fixture-owned sessions: native JavaScript
  navigation from `page.html` to `next.html` updated the saved target; top-level
  close and Open as text passed. Captures are under that output directory.
  Egui captures exclude the OS webview overlay, so they do not prove its pixels.
  macOS 12–13 fallback, Linux rendering and live radio/audio output remain untested.

## 2026-09-18 — Diff preview and settings review fixes

- New diff-layout and editor-close-timeout controls require the daemon's
  `diff-close-settings-v1` capability; older daemons show disabled controls with
  an explanation instead of silently losing changes.
- Markdown diff snapshots reuse the editor preview's document-relative link
  resolution, scheme filtering, bounded local-image loader and resource cleanup.
  Reopening a diff applies both Unified and Side by side defaults explicitly.
- Focused regressions cover capability-gated controls, reopening after switching
  the default to Unified, snapshot links/images, refreshed link hooks and cleanup.
- `cargo test --workspace --all-features --locked --offline -- --test-threads=1`:
  391 passed, one existing real-PTY test ignored. Workspace Clippy with all
  targets/features and `-D warnings`, formatting and diff whitespace checks passed.
- Native GUI clicks and a live older daemon were not exercised; compatibility
  gating and rendering were verified with isolated state and headless egui tests.
  No live daemon was restarted.

## 2026-09-18: responsive GUI services

The GUI now uses tracked async services, bounded native pools, async Unix IPC and
Neovim transport, an async temporary-child supervisor, prepared PCM audio output,
and an operation-based exit checkpoint. No running user daemon was restarted,
no release was deployed, and AGENTS.md was unchanged.

### Automated and native evidence

- Formatting, workspace Clippy with all targets/features and warnings denied,
  workspace builds, and the async-boundary source guard passed.
- Serial macOS workspace tests passed: 299 app, 65 core, 22 daemon, 12 hook,
  9 integrations, and 8 xtask tests. Explicit hardware/PTY tests are separate.
- Real-PTY integration passed with isolated state, including reconnect identity,
  worktrees, oversized snapshots, history, helper recovery, and shutdown safety.
- Release native fixtures passed for editor lifecycle, clean/dirty file close,
  focus/close, Markdown, blocking Markdown prompts, images, reviews, legacy
  daemons, GUI control, and multiple daemon generations. Captures are under
  `target/validation/async-services-final/`.
- Independent Linux workspace builds/tests and real-PTY integration passed in a
  disposable container. With Neovim 0.11.5, the Xvfb images, file-close,
  Markdown, reviews, legacy-diff, and control fixtures all passed.
- The muted live 103FM check produced PCM on the default output device in
  5,097.5 ms and released the stopped pipeline in 56.3 ms. This is one bounded
  network/device observation, not a service-availability guarantee.
- The muted local-audio check passed pause, seek while paused, resume, and natural
  completion using a generated WAV and the real default output device.

Focused regressions cover bounded admission, queued/executing cancellation,
panics, continuous reaping, blocked native workers, process-group cleanup,
fragmented/oversized IPC, uncertain mutations without replay, independent editor
progress during simultaneous radio/Git/Neovim stalls, stale snapshot ordering,
unavailable-owner records, preview cancellation, and GUI request deadlines.
Native tests exposed and fixed non-finite initial image-scene geometry and duplicate
editor creation on rapid explorer clicks. A cancelled Markdown preparation now
forces a fresh read without replacing cached unsaved text during a prompt.

### Release measurements

The same isolated fixture drove 100 rapid station switches and focus actions with
loopback radio/Neovim servers withholding responses and a stalled mock Git child.
The pre-change build came from the recorded Git HEAD with instrumentation only;
the original services/audio engine were retained. The corrected harness launched
both versions. The baseline does not expose pipeline cleanup counters, so its
Stop figure is acknowledgment latency only.

| Measurement | Pre-change release | Migrated release |
| --- | ---: | ---: |
| Focus acknowledgment p95 | 35.36 ms | 16.75 ms |
| Station-switch acknowledgment p95 | 49.85 ms | 15.99 ms |
| Stop acknowledgment | 32.29 ms | 11.67 ms |
| Maximum UI result-processing pass | 3.03 ms | 0.30 ms |
| RSS before / after short run | 190,624 / 203,280 KiB | 198,192 / 206,976 KiB |
| Threads before / after | 28 / 33 | 30 / 29 |
| Descriptors before / after | 38 / 38 | 46 / 43 |

Reports and baseline instrumentation are in:

- `target/validation/async-services-baseline/`
- `target/validation/async-services-release-short/`
- `target/validation/async-services-soak/partial-soak.json` (stopped at the user's
  request; last resource sample at 1676 seconds, not a completed
  30-minute acceptance run)

CPU percentages are observations, not portable assertions. The extended fixture
forces repeated rendering of six terminal panes; a CPU sample during the soak
showed terminal rendering/OpenGL work while async and decoder workers were parked.
The sample is in `target/validation/async-services-audit/soak-cpu-sample.txt`.
The result-processing timer measures service-result application, not all renderer
or OS compositor work. Audible quality and Linux physical audio hardware were not
validated; the device checks were muted on macOS.

### Fixture isolation incident

Early fixture runs inherited `TERMINATOR_CATALOG_DATA`, catalog runtime and
generation variables from the parent environment. Despite temporary data paths,
the fixture daemon accessed shared project/settings catalog state. This explains
the initial integration failure reporting 26 projects and invalidates those early
runs as isolated evidence. The harness now removes every inherited `TERMINATOR_*`
variable before applying fixture-owned values, with a regression test. Daemon
startup now also rejects a generation whose registered endpoint does not match
its data/runtime paths.

A read-only audit found 10 project records matching the temporary-fixture path
pattern, including an ID from this run. The audit is
`/tmp/terminator-fixture-catalog-audit.json`, without credentials. Shared settings
were written by affected fixtures, but their previous values are not known. No
live-catalog cleanup or guessed settings rollback was performed. All subsequently
reported integration/native results used the corrected isolation.

### Fixture catalog repair (2026-09-18)

At the user's request, removed the ten audited temporary-fixture project entries
under the daemon's coordination lock in a single SQLite transaction. None had
session references in registered generation stores; all 16 other projects,
settings, selected project, worktrees, and session stores were preserved. A
private SQLite backup was saved beside the catalog as
`catalog.before-fixture-repair-20260918T183633.sqlite3`. Integrity and post-write
checks passed, and a subsequent read confirmed zero audited fixture entries.

Before repair, the current shell was already `/bin/zsh`; current settings agreed
across the saved generation states. No settings rollback was needed for the
observed `/bin/sh` override, and no older settings snapshot was applied. This
does not reconstruct an exact pre-incident settings history. Repair evidence is
in `/tmp/terminator-fixture-catalog-repair.json`. No daemon was restarted and no
session was stopped.

## 2026-09-18: slow new tabs and tab switching — Git sidebar

The affected GUI was PID 96951 (`target/debug/terminator`), using the isolated
`/tmp/terminator-ux/run/gui.sock`, not the older installed GUI initially sampled.
Its active terminal cwd was `meta-dao`; a read-only Git status counted 23,315
changed files. A five-second live sample attributed 1,492 of 1,815 main-thread
samples (82%) to the Git sidebar, with 1,199 samples in `appearance::file_row`.
The sidebar constructed every file's widgets, labels, tooltips and context menus
on every frame, including off-screen entries. This work blocks event processing
and completion application on the GUI thread. The same loop exists before the
async migration (8439dd4); this capture identifies rendering work rather than an
async wait. Debug compilation increases its cost.

The sidebar now allocates layout space for clipped rows without building their
widgets. A focused test with 23,315 entries verifies fewer than 40 constructed
rows in a 400-point viewport and preserves total scroll height. The test passed;
formatting, compile and whitespace checks passed. The running GUI has not been
replaced: post-relaunch live latency is not yet measured. Capture:
`target/validation/ui-latency-investigation/slow-debug-gui.txt`.

## 2026-09-20: native vim-mode usability review (cursor, mode, undo, arrows, copy/paste)

Complaints traced to focus ownership, not the vim engine (`u` undo and `:`
ex commands were already correct at engine level): the file view never took
focus on open, header Save/Reload clicks stranded focus on the buttons, and
handled keys leaked to egui focus/menu handling. Fixed with a stable
`source_focus_id` per file (autofocus when nothing holds focus, focus handed
back after every header-button click), consumed handled keys (arrows stay in
the file, Escape keeps editor focus), an I-beam hover cursor, a block cursor
that redraws the covered cell legibly, and a colored `-- MODE --` badge in
the pane header next to the existing status line. IntelliJ-style shortcuts
now work in every mode including vim: Cmd/Ctrl+C copies the selection (else
the cursor line), X cuts, A selects all, V pastes at the cursor, Z/Shift+Z
undo/redo via new `VimEngine::{copy_text, cut, paste_text, select_all, undo,
redo}` ops. `u` now delegates to the same `undo` path. Evidence:
`terminator-native-edit --lib` 40/40 (11 new), app `native` filter 8/8,
`cargo fmt --all --check` clean, workspace clippy clean. No daemon restart,
no session touched.

## 2026-09-21: native vim follow-ups (insert echo, footer, `/` search)

Three reports fixed. (1) `i`/`o` typed themselves: the keypress that opened
Insert mode arrived twice, once as a discrete vim key and once as a Text
event. Handled discrete printable chars are now recorded and their single
Text echo dropped (`echo_of_handled_key`; multi-char IME/paste input never
counts as an echo). (2) No command footer: the unconstrained scroll area
filled the pane and pushed the status line out of sight; the scroll height
is now capped to reserve the footer, which shows `-- MODE --` plus a
`command_prompt` (`:ex` or `/search`). (3) No vim search: `/pattern`+Enter
jumps to the next literal case-sensitive match with wrap, `n`/`N` cycle,
empty pattern repeats the last search, no match bells; jumps (and `G`/`gg`)
raise a scroll request the view fulfills via `scroll_to_rect`, so the cursor
row is revealed without fighting user scrolling. Evidence:
`terminator-native-edit --lib` 46/46 (6 new), app `native` filter 8/8,
`cargo fmt --all --check` clean, workspace clippy clean.

## 2026-09-21: footer trim, `:q` probe, stale-text fix

Footer now shows command content only (`:ex` / `/search` while typing);
mode and cursor live solely in the pane header badge. A headless widget
driver (synthetic Key+Text events through the real `show_source`) proves
`:q`+Enter emits `Effect::Quit` and that the `i` echo no longer types,
so the reported `:q` failure is not in the widget path — remaining
suspects are a stale pre-fix build or the correct vim refusal on a dirty
buffer (shows "No write since last change"). Also fixed: Text echoes in
non-Insert modes are now discarded, so the `:`/`q` of a command line can
never leak into a later Insert session. Evidence:
`terminator-native-edit --lib` 48/48 (2 headless widget tests),
`cargo fmt --all --check` clean, crate and workspace clippy clean.

## 2026-09-21: ex write/quit matrix (`:w :q :wq :x :qa` + `!`)

`:wq`/`:x` could never close: the write is async, so the Quit effect from
the same command always saw a dirty buffer and refused (leaving a stale
"No write since last change" error). Writes now close via the existing
save-settled path (`WriteQuit`, deferred past the save). New effects
`SaveForce` (`:w!`), `WriteQuit { force }` (`:wq`/`:x`/`:qw` + `!`),
`QuitAll { force }` (`:qa`/`:qa!`, closes every native tab, dirty tabs
block with a count unless forced). `:q` on a clean buffer was already
correct through the widget (headless proof) and the close path reads
correctly, so a remaining `:q` failure needs a distinguishing detail
(dirty dot, error line, build age). Evidence:
`terminator-native-edit --lib` 49/49, app `native` filter 8/8,
workspace clippy clean, fmt clean.

## 2026-09-21: `:q` resurrection bug — closes deferred past workspace check-in

`:q` on a clean buffer fired Quit and ran the close, yet the tab sprang
back on the next frame. Root cause: the workspace is removed from
`layouts` while it renders, so `close_native_tab` (which searches
`layouts`) found no tab, dropped only the buffer, and the next frame
recreated the buffer under the surviving tab. Fix: in-render closes
(`:q`/`:q!`, save-settled `:wq`, `:qa` resolution) defer through
`pending_native_close`/`pending_quit_all`, drained after the workspace is
checked back in; modal/quit flows keep synchronous direct closes.
Proven with throwaway GUI fixtures (since removed): `:q`+Enter closes a
clean tab, and `i`+type+Escape+`:wq`+Enter saves the edit to disk and
closes. A `native-file` fixture target (test-gated) stays for future
cases. Evidence: focused suites 49/49 + 8/8, workspace clippy clean,
fmt clean.

## 2026-09-21: `:q`/`:q!`/`:wq` GUI probes + `!` key passthrough

Throwaway GUI fixtures (removed after) drove the real native view:
`:q`+Enter on a clean tab closes it; `i`+type+Escape+`:wq`+Enter saves
the edit to disk and closes; `:q`+Enter on a dirty tab refuses with the
"No write since last change (add ! to override)" error and the tab stays
open with the dirty dot; `:q!`+Enter on a dirty tab closes with the file
untouched. The app stayed responsive across all multi-second runs (mode
badge, footer prompt, and error line all updated live). Also fixed: keys
reported by their symbol (`!` instead of shifted `1`) now resolve via
`symbol_or_name`, so `:q!` is typeable on every backend. Kept: the
test-gated `native-file` fixture target. Evidence: 50/50 + 8/8 focused
suites, workspace clippy clean, fmt clean.

## 2026-09-21: `:qa` scope report — no app-exit path, probes inconclusive

`:qa` implementation only collects `Tab::NativeEditor` paths and only
removes those tabs; it sends no viewport/exit commands, and app exit runs
exclusively through window-close/updater paths, so there is no code path by
which `:qa` closes terminals or quits the app. A GUI probe (two native
tabs + `:qa`) could not complete: the fixture GUI repeatedly went silent
with no capture, and the committed `file-close` fixture now also fails
(explorer double-click opens no daemon editor) although it touches none of
this work's code paths — the fixture environment itself is currently
unreliable (no parallel-app edits since Sep 20 evening; no leaked fixture
processes; disk fine). `:qa` needs a re-probe from a clean environment.
Evidence: 50/50 + 8/8 focused suites, workspace clippy clean, fmt clean.

## 2026-09-21: `:qa` panic — empty workspace broke the dock Deref invariant

`:qa` emptying a workspace panicked at `workspace.rs:271`
(`tabs[0]`, len 0). `Workspace` derefs to the active top-level tab and
every pane remover (`close`, `strip_player`, `remove_session`) restores
the non-empty invariant via `normalize` — except `close_native_tab`,
which retained inline. Fix: new `Workspace::drop_empty_tabs`
(retain + normalize), used by `close_native_tab`. Regression test
`emptying_every_pane_keeps_dock_access_usable` replays the exact
sequence and exercises both Deref impls; it fails on the old inline
retain and passes with the fix. (No `unsafe` in this path — the panic
was the safe fail-stop, not memory unsafety.) Evidence: workspace
39/39, native-edit 50/50, workspace clippy clean, fmt clean.

## 2026-09-28: multi-line paste — backspace stuck on newline

Report: pasting multi-line text at a shell prompt left backspace stuck at a
newline — it would not go to the previous line and keep deleting. Cause: the
paste paths wrote clipboard text to the PTY verbatim, so each newline was
accept-line and the paste ran line by line; there was no single editable
buffer whose newlines backspace could cross. Fix: `egui_term::paste_input`
normalizes newlines to CR and wraps the text in `ESC[200~…ESC[201~` when the
application enabled bracketed paste (mode 2004), used by both paste paths
(widget `Event::Paste`, context-menu Paste). Real-PTY before/after in
`egui_term::view::paste_tests`, driving interactive zsh through the widget's
own backend (skipped when zsh is absent):

- after (`bracketed_paste_stays_one_editable_block_and_backspace_crosses_newlines`):
  the paste lands as one block (nothing submitted before Enter), and17
  backspaces delete the second line and its newline so a typed `4` prints
  `424` from `$((7*6))4` — the joined line. Fails against the pre-fix
  encoding twice over: the wrapped-bytes assertion, and the oracle
  (`paste must not submit its lines`, `42` printed without Enter).
- before (`raw_multi_line_paste_submits_each_line_instead_of_staying_editable`):
  raw bytes with bare newlines print `42` without Enter — the bug pinned.

Encoder unit tests pin the bytes (bracketed vs plain, CRLF once, empty).
Manual pyte screen dumps agreed: wrapped paste + zsh `bindkey -e` deletes
across every newline back to the prompt; raw paste executes each line and
deletion stops at the prompt. Note: zsh in vi keymap
(`vi-backward-delete-char`) never joins lines by shell design; emacs keymap
(`bindkey -e`, the reporter's setup) does. Evidence: egui_term 58/58,
workspace clippy `-D warnings` and fmt clean, full workspace tests green
(`navigation_tests::removing_projects_only_hides_sidebar_entries_and_survives_snapshots`
is a pre-existing flake under parallel load: fails ~3/4 runs on the clean
tree too, passes in isolation).

## 2026-09-28: native editor — backspace stuck on newline after multi-line paste

Same symptom in file tabs (`native_edit`, reported as a follow-up): paste
multi-line text, backspace deletes to the first newline and freezes — it
would not go to the previous line. Cause: `clamp` treats a trailing empty
line as the file's final newline and un-parkable in every mode, so deleting
the last line's content yanked the cursor from just-past-the-newline to line
start (`(0, 0)`), where `char_idx == 0` makes backspace a permanent no-op.
Insert could never delete the joining newline. Fix: insert mode may hold
just-past-a-trailing-newline (`clamp` uses the raw last line), so backspace
deletes the newline and keeps going; modes that cannot hold that spot (ESC,
normal-mode `paste_text`) settle at the end of the last real line via
`settle_cursor` instead of line start — which also fixes pastes ending in a
newline parking the cursor at the start of the pasted last line, and typing
after Enter prepending at line start on newline-less buffers. Vim's
"final newline is not a line" convention for normal-mode motions is
unchanged (`hjkl_moves_with_counts_and_clamps` stays green).

Regressions (mutation-checked both halves): `backspace_after_a_multiline_
paste_deletes_across_the_newlines`, `enter_then_typing_continues_on_the_
next_line`, `esc_from_just_past_a_newline_lands_on_the_previous_line_end`,
`paste_ending_with_a_newline_leaves_the_cursor_on_the_last_line`. With the
clamp fix reverted, the first three fail; with `settle_cursor` no-op'd, the
ESC and paste tests fail. Evidence: native-edit 55/55, workspace clippy
`-D warnings` and fmt clean, full workspace tests green (same pre-existing
navigation flake as the entry above).

## Terminal rendering CPU follow-up (2026-09-30)

A five-second sample of the installed GUI 0.69.0 (PID 64314) showed terminal
painting, palette/hash-table construction, color parsing, and OpenGL submission.
Separate process snapshots reported GUI CPU of 20.8% and 28.3%, with daemon CPU
of 4–5%. Sampling includes display/XPC waits: stack proportions are not CPU
percentages and do not establish the exact repaint trigger. These are baseline
observations, not before/after measurements of this change.

The checkout now shares a PTY-output repaint budget across visible panes, tied
to actual paints rather than each subscription's independent immediate wake.
It also caches the configured terminal theme, shares the default theme, and
resolves named/indexed colors through a pre-parsed array instead of per-cell hex
parsing and per-frame ANSI hash-table construction. Palette preview/revert still
invalidates the host cache; hidden panes retain their no-wakeup behavior.

Validation: `cargo test -p egui_term --locked --offline` passed 62 tests;
`cargo test -p terminator --lib --all-features --locked --offline` passed 484
with three ignored. App/widget all-target/all-feature clippy with `-D warnings`,
workspace formatting, explicit vendored-source formatting, and diff whitespace
checks passed. Tests cover shared repaint deadlines, avoiding an extra immediate
wake after a scheduled frame, immediate output after idle, context isolation,
color values/fallbacks, and theme preview/revert.

No native GUI comparison or post-change CPU measurement was performed. The
installed GUI and live daemon were not replaced or restarted. Remaining full-window
rendering costs and animation-driven repaints have not been eliminated; measure
the same visible terminal workload on the new build before claiming a CPU target.

## IDE sidebar visibility (2026-09-30)

IDE mode previously rendered both sidebars with `visible || ide_mode`, overriding
visibility flags changed by toolbar buttons and shortcuts. Sidebar rendering now
honors the saved flags in either mode; switching IDE mode still preserves those
flags and widths. Hidden Info sidebars also stop requesting resource samples.

The headless `ide_sidebar_toggles_reclaim_layout_space_and_restore_it` regression
renders the actual sidebar panels, toggles each side off through the shortcut
handlers shared by the buttons, verifies reclaimed center width, and toggles both
back on. Native mouse interaction with the installed app has not been exercised;
no app/daemon restart or installation was performed.

## Sidebar text field focus (2026-09-30)

`focus_terminal` in vendored `egui_term` requested keyboard focus every frame a
pane was the active session. Since terminals repaint after the sidebars, clicking
a sidebar text field focused it and the terminal reclaimed focus in the same
frame, so fields like Explorer "Find in folder" never held focus and keystrokes
reached the shell. Focus is now requested only when no widget is focused or the
terminal itself already holds it; egui's press-based focus surrender returns
focus to the terminal on a click.

Regression `terminal_focus_does_not_steal_from_another_widget` (egui_term) covers
the steal; `cargo test -p egui_term --locked --offline` passed 63. No native mouse
validation against the installed app was performed.

## Release-gated CI and pruned non-resumable sessions (2026-09-30)

The failing `master` E2E run came from the daemon change that drops ended
sessions without an agent resume command (plain shells, file editors) together
with their scrollback. The xtask fixtures still asserted that ended sessions
persist, so `harness::session` panicked with "session exists". Fixtures now
assert the pruned behavior (`session_present`), and fixtures that specifically
measure history storage or cross-restart notification persistence attach a
resumable agent so pruning keeps the record.

CI is now release-gated: `ci.yaml`, `security.yaml`, and `scorecard.yaml` expose
only `workflow_call`, with no push, pull_request, merge_group, or schedule
triggers. `release.yaml` calls all three as reusable workflows on the release
revision, and the macOS/Linux builds depend on the checks job. Local validation:
`cargo xtask integration` and `cargo xtask idle-close` passed end to end; xtask
fmt, clippy `-D warnings`, and tests passed. No GitHub-hosted run was triggered
from this checkout.

## Sidebar and tab-strip polish (2026-09-30)

Ended non-resumable sessions are pruned by the daemon; the GUI now drops their
stale terminal tabs automatically (`App::prune_unavailable_tabs` each frame while
connected, plus the painted-pane fallback) instead of showing a "Session record
unavailable" placeholder. Summary lost its project-name label, and the Explorer
toolbar's text toggles/search row and the Git/IDE-strip controls now pin their
`interact_size` so all icons resolve to a shared 22pt square. The strip keeps
accepting input while Settings, Player, palette, or search cover the main
workspace; true modals still suspend it.

Regressions: `ide_strip_trailing_controls_share_one_row`,
`explorer_toolbar_controls_share_one_row`, `contents_search_queues_a_query`,
`strip_input_stays_enabled_under_center_views`,
`exited_non_resumable_session_closes_its_tab`. `cargo test -p terminator
--features test-support --lib` passed 491; app clippy `-D warnings` and
workspace `cargo fmt --all --check` passed. Native rendering was not exercised.

## Terminal tab icons on every surface (2026-09-30)

Agent brand plus hook lifecycle status now paint on all terminal tabs. The
workspace strip already had them. Main-canvas split-pane captions gained them
via new `TerminalBarSpec::brand/status_icon/status_tint/spin` fields with a
session-kind glyph fallback for plain shells, and IDE lower-pane native dock
tabs gained them via new vendored `TabViewer::tab_leading_width` /
`paint_tab_leading` hooks (`tab_title` reserves the width, shifts the title,
and returns the icon rect; the leaf paints it, including the drag ghost).
Vendored change documented in `vendor/egui_dock/UPSTREAM.md`.

Regressions: `terminal_bar_leading_icons_shift_the_title_right`,
`strip_tabs_reserve_leading_icons_for_every_terminal`. `cargo build
--workspace --locked` and workspace clippy `-D warnings` passed; both new
tests and the surrounding tab/caption suites pass. The full workspace suite
still reports failures in socket/HTTP/radio/nvim/timing tests (sandbox
`Operation not permitted`, unrelated UI code untouched) plus one
`explorer_query` failure from a concurrent in-progress sidebar refactor.
Native rendering was not exercised.

## Sidebar scrolling CPU fixes (2026-09-30)

Installed GUI 0.78.0 (PID 75593) showed 16–27% CPU during a 15-second
observation; scroll timing was not confirmed. A five-second sample saved to
`/private/tmp/terminator-sidebar.sample.txt` included project sorting and
project/session row rendering, but mostly idle main-thread samples. This
does not establish the cause of prolonged CPU after scrolling.

Projects, History, notification groups and live-agent lists now reuse prepared
models and shared session/notice indexes. Invalidation follows presentation
reconciliation, snapshot replacement, local notice actions, snooze expiry and
presence freshness, plus the relevant sort/filter preferences. Project name
sorting avoids activity scans; History folds activity records once. Worktree
relationships, counts and faces are indexed, and Projects has one scroll area.

Explorer caches a flattened expanded tree, labels and directory watch targets;
refresh, root, expansion, ignored-file visibility and query changes invalidate
it. Git borrows its context instead of deep-cloning it per frame, reuses grouped
trees and labels, and stores subtree counts. Accepted filesystem results
invalidate file models; stale results do not. Off-screen session/live-agent
rows and notification cards skip widgets; variable-height terminal cards reuse
measured heights until content, width or style changes. Shared row heights no
longer grow with ambient interaction size. Search reserves every file header
and the actual 20-point hit rows, including when clipped. Git uses its actual
20-point rows for clipped geometry as well.

Focused all-feature suites cover sidebar rendering, agent inbox actions and
live grouping, unread selection, Explorer, History, appearance, presence,
search geometry and refresh invalidation. New regressions check model reuse,
snapshot/filter/local-action invalidation, snooze deadlines, directory refresh,
clipped card height and terminal-card resizing. App all-target/all-feature
strict Clippy, formatting and diff checks passed. The waiting-badge fixture now
applies notification changes as snapshots, matching the production cache
invalidation boundary rather than bypassing it with direct state writes.
Native scrolling and before/after CPU with the changed binary have not been
verified. The installed GUI and daemon were not replaced or restarted.

## Automatic terminal attachment recovery (2026-10-10)

Visible terminals now retry attachment after 1, 2, 4, 8, 16, then 30 seconds,
without a permanent three-failure stop. A connection that remains open for
10 seconds resets the delay. Retry now remains available. Helper lookup and
spawn errors also use the delay. The GUI retains spawn errors and failed helper
exit status. Attachment retries preserve the original session and never start
a new shell. Existing process-death and owner-lock checks for daemon recovery
remain in place; dead owners' sessions become interrupted.

Validation: `cargo test -p terminator --lib --all-features --locked --offline`
passed 648 tests, with four ignored, with local socket access. The sandbox run
had 14 socket permission failures. Strict app all-target/all-feature Clippy,
workspace binary build, formatting, and diff checks passed.

New tests cover capped delays beyond three failures, independent terminal
delays, and GUI retries without a click or a new session. The expanded ignored
`dead_service_recovers_attachment_and_exit_checkpoint` test passed with isolated
real daemon/PTY access: after eight simulated failures, the GUI bridge returned
shell output through the original session, whose PID remained unchanged. It
then verified dead-daemon replacement, interrupted old sessions, new attachment,
and exit persistence. Native desktop rendering and affected users' installations
were not tested. No installed app or live user daemon was replaced or restarted.

Additional confidence checks passed for a real Retry now pointer click and no
attachment attempts to an unavailable owner. The real daemon/PTY fixture also
injects failed bridge exits after a slow connection, verifies the 30-second
delay, reconnects with a new bridge, and checks that late exit events from the
previous bridge cannot remove it. An injected 10-second connection age clears
the delay and error; a subsequent failed exit starts at one second. Session ID,
shell PID, and live session count remain unchanged across bridge failures.
These time and exit-event injections test GUI handling deterministically;
daemon startup, attachment transport, shell output, and daemon death recovery
use real processes. Strict app Clippy passed again after these test additions.

## Windows package metadata timeout (2026-10-11)

GitHub Actions run 38090067722, job 114327082718, completed the Windows release
build but failed during packaging with `Command timed out after 20s`. The
Windows packaging path uses the 20-second fixture helper for `cargo metadata`
to collect dependency licenses. That call now has a separate five-minute
limit and error context. The dependency graph, license collection, output
limit, and fixture command deadlines are unchanged.

Local macOS validation: all 63 xtask tests passed with
`cargo test -p xtask --locked --offline`. Strict xtask Clippy, formatting,
and diff checks passed.
The Windows package and hosted job have not been rerun.

## Muse scrollback after pane reconnect (2026-10-12)

The daemon now uses a vendored vt100 0.16.2 with two narrow parser changes:
retain history from regions starting at the first row, and handle `CSI 3 J`
in stream order. Attachment snapshots move every replayed row into history
before restoring the visible screen. This fixes scrolling after a terminal
tab is hidden and shown, without requiring a resize. The daemon no longer
rebuilds its parser after a clear, which previously lost history generated
later in the same read.

Validation on macOS:

- `cargo test --workspace --all-features --locked`: 1,086 passed, 4 ignored.
  The final daemon-only run passed all 54 tests. Six new regressions cover
  bounded-region retention, fixed-header exclusion, small and capped history,
  attachment replay through alacritty_terminal, same-read clear/output ordering,
  and alternate-screen content, modes, colors, and notification exclusion.
- Workspace Clippy with all targets/features and `-D warnings`, formatting,
  and diff checks passed. The workspace binaries and examples were built with
  `terminator/test-support`.
- `target/debug/xtask integration` passed with isolated real PTYs, including
  attachment, recovery, helper ownership, and editor/review paths.
- Native `scrolling-bounded`, `scrolling`, and `agent-wheel` passed. The new
  bounded-region fixture uses a producer that does not redraw on resize and
  switches away from and back to its tab. Observed wheel offsets were
  `0 → 8 → 0 → 8 → 0`, with unchanged shell PIDs.
- Replayed the prior public offline-echo capture from installed Muse
  `1.4.4-R5419.1` through the final daemon feeder and snapshot function.
  Reattachment now restores all 179 daemon-retained rows and reaches offset 8
  before a resize; the previous attachment had zero history. Reattaching after
  the captured resize redraw retains 182 rows, including output after the clear.

Artifacts are under `/tmp/terminator-muse-fix-native` and
`/tmp/terminator-muse-fix-*.log`. No account-backed Muse call was made. The
installed application and running user daemon were not replaced. Linux,
Windows, and hosted CI were not run for this change.

## Copy terminal paths while hovering or selecting (2026-10-12)

The file-menu input gate also disabled terminal copy handling and removed
terminal focus. Copy now uses the active terminal's selection or the underlined
hover target independently of the hover-menu input gate. Cmd+C, native copy
events, and Ctrl+C copy that text; duplicate control-key/text events are consumed
so copy does not send an interrupt. Hover copy uses the resolved path, including
line/column suffixes, just like the file menu's Copy action. It keeps the original
menu target when the pointer crosses a nearby path. With neither selection nor
hover target, events remain available to ordinary terminal Ctrl+C handling.
Focused text fields and native editors keep copy ownership. Other modal and
editor-close gates still apply. Main, IDE-strip, and floating terminal panes
use the same copy rule.

Validation on macOS:

- Full workspace tests with all features: 1,091 passed, 4 ignored. Added positive
  copy tests for Ctrl+C, Cmd+C, native copy, control-text input, and Unicode paths;
  negative tests cover empty selections, key releases, ordinary text, Alt chords,
  unrelated paste events, repeated consumption, and modal/editor-close gates.
  The final app-only run passed 653 tests, with 4 ignored.
- Workspace Clippy with all targets/features and `-D warnings`, formatting,
  and diff checks passed. Final xtask Clippy passed after extending the fixture.
- Native `hover-menu` passed all existing target-retention and dismissal cases.
  Its new selection fixture copied `first-file.rs` three times with Ctrl+C and
  Cmd+C while one original file menu stayed open, including movement over the
  adjacent path. A focused Explorer search then copied `FIELD COPY SAMPLE`
  instead of the terminal selection. No interrupt reached the shell, and its
  PID stayed unchanged. The fixture records and removes CopyText output commands
  before they reach the system clipboard.
- The final hover-only fixture uses no selection and deliberately hovers a pane
  rendered after the focused shell. Cmd+C copies the underlined path before its
  menu opens. Ctrl+C and Cmd+C then copy the original resolved path three more
  times while the pointer crosses an adjacent link and the menu stays fixed.
  After closing the menu and moving onto blank terminal space, Ctrl+C triggers
  the focused shell's interrupt trap exactly once. The native hover-menu fixture
  is included in `gui all`.
- Native `scrolling-bounded` passed again with the final copy build.

Artifacts: `/tmp/terminator-copy-fix-native`,
`/tmp/terminator-hover-copy-fix-native`, and their matching log files. These are
synthetic input events processed by the native GUI. Physical keyboard input,
Linux, Windows, and hosted CI were
not tested. The installed application and running user daemon were not replaced.

## Explicit terminal link menus (2026-10-12)

Removed automatic file/URL hover menus and their timer state. Hover keeps the
underline and pointing-hand cursor. A primary click or a fresh Ctrl/Cmd press
over a recognized link opens its action menu; modified clicks use the same menu
instead of opening a file directly. The modifier request is captured before
global shortcuts consume their keys. Holding a modifier while moving onto a
link does not open a menu, and a keyboard chord does not count as a standalone
modifier press. Selection drags and terminal application mouse reporting keep
their existing input path. Dismissal does not restart a hover timer.

Validation on macOS:

- Final workspace tests with all features: 1,090 passed, 4 ignored. Modifier
  tests cover fresh Ctrl/Cmd presses, holding and release, copy chords, focus
  loss, and reuse of the same activation across panes in one frame.
- Workspace Clippy with all targets/features and `-D warnings`, formatting,
  and diff checks passed. Workspace binaries/examples were built with
  `terminator/test-support`.
- Native `hover-menu` passed. Passive hover and modifier-held hover stayed
  closed. Fresh Ctrl, Cmd, and primary clicks opened a menu. Existing target
  retention, Escape/dismissal, selected/hovered copy, focused-field copy, and
  ordinary Ctrl+C interrupt checks passed. A URL click opened its menu and
  copied its URL without navigating. These fixtures are included in `gui all`.
- Existing terminal-action and floating-pane fixture scripts now use explicit
  clicks for their file menus. Those larger fixtures were not rerun here.

Artifacts: `/tmp/terminator-explicit-link-menu-native` and matching test/build/
Clippy logs. Input was injected into the native GUI. Physical keyboard input,
Linux, Windows, and hosted CI were not tested. No installed app or running user
daemon was replaced.

## Linux hover-menu interrupt fixture (2026-10-12)

The release run `run-m6hxEW` passed the hover-copy checks but timed out while
waiting for the focused shell's interrupt trap. An isolated Linux PTY reproduced
the cause: `/bin/sh` is dash, which does not run the INT trap at its interactive
prompt. The same trap runs while a builtin `read` is active.

The fixture now uses a read loop and waits for its ready marker before GUI
actions. It still requires four path copies and exactly one ordinary Ctrl+C
interrupt. No application input code changed for this fix.

Validation: the complete native `hover-menu` fixture passed in the cached Linux
ARM64 release image with Xvfb, D-Bus, Openbox, and Glow, and on macOS after a
workspace test-support build. Formatting, diff checks, and xtask Clippy with
all targets and `-D warnings` passed. The complete release suite was not rerun.

Artifacts: `.artifacts/hover-menu-fix/native/hover-menu` (Linux) and
`/tmp/terminator-hover-menu-fix-macos-rebuilt/hover-menu` (macOS).

## LSP startup test timing (2026-10-12)

GitHub Actions job `114837924564` in run `38257094262` failed at the
`spawn accepted` assertion in `supervised_spawn_needs_no_caller_runtime`.
The `/bin/true` child can exit and close its input channel before the caller
queues `initialize`. An immediate `None` and a later `Down` event are both
valid results. The test now accepts either result and requires exactly one
recorded failure after the server entry is removed. It still runs without a
Tokio runtime on the caller thread. Application code did not change.

Validation: all 12 LSP manager tests passed on macOS with all features. In the
cached Linux ARM64 release container, nextest ran those 12 tests for 100
iterations; all 1,200 test executions passed. Formatting, diff checks, and
application library Clippy with all features and `-D warnings` passed.
The hosted Ubuntu x86_64 job and complete workspace suite were not rerun.

## macOS stapler ticket lookup retry (2026-10-12)

Release job `114895228969` in run `38272432277` signed and notarized the app
and DMG successfully. DMG stapling then failed with error 68 after Apple's
CloudKit ticket service connection was lost (`NSURLErrorDomain -1005`).

The release workflow now retries app and DMG stapling only for error 68, with
at most five attempts and delays of 15, 30, 45, and 60 seconds. Other errors
stop at once. Exhausted retries retain the error status. Notarization acceptance,
stapler validation, signature verification, and app Gatekeeper checks remain
required.

Validation: workflow YAML parsing, Bash syntax, ShellCheck, and diff checks
passed. A stubbed stapler check covered immediate success, transient recovery,
retry exhaustion, a permanent error, and a permanent error after a transient
error. The checks also verified both app/DMG call sites and validation gates.
No live signing, notarization, stapling, or hosted release rerun was performed.

## rustls and native editor follow-up (2026-10-14)

`Cargo.lock` now resolves rustls 0.23.46 for the app's reqwest TLS path. The
native editor gained a file/symbol breadcrumb, recent and pinned file access,
and a read-only LSP References list with click navigation. This continues the
IDE Phase 3 work. At this earlier validation point, cross-file rename was
pending; the later Phase 3 entry records its implementation. Completion was
optional in the original plan and remains outside the supported native LSP UI.

Validation: `cargo fmt --all`, `cargo check --workspace --all-targets
--all-features --locked`, `cargo clippy --workspace --all-targets --all-features
--locked -- -D warnings`, and `cargo test --workspace --all-features --locked`
passed locally. The references request and response parser has a focused test.
`cargo tree -i rustls --locked` showed rustls 0.23.46 as the sole resolved
version. Native GUI interaction was not rerun. A fresh `cargo audit` fetch
could not write to the sandbox's read-only advisory database path; the local
stale database reported no rustls findings and is not current audit proof.

## Native editor colors and command footer (2026-10-14)

The Tree-sitter color resolver now asks the bundled theme for concrete
keyword and quoted-string scopes. JavaScript `import` and module strings
render with colors distinct from plain text. The source scroll viewport now
keeps its full pane height for short files and reserves one fixed footer row,
so `:` and `/` prompts stay at the bottom for short and long files.

Validation: focused JavaScript color and short/long footer geometry checks
passed. `cargo fmt --all --check`, strict workspace Clippy, and the full
workspace test suite passed. The first full test run had 14 local-socket
permission failures in the sandbox; the same suite passed with local socket
permission (662 app tests, plus the other workspace suites). A rebuilt native
GUI was not visually inspected.

## Native editor footer alignment and context menu (2026-10-14)

The fixed command/search footer now paints at the left edge of its row. The
source hit area fills blank editor space, and secondary click opens a native
context menu with edit, find, save, path-copy, Open file, and supported LSP actions.
Right-click preserves an existing text selection. Go to definition, references,
and hover are shown as disabled for languages without a Terminator LSP server;
the header References action uses the same gate. Only Rust and Python have
native-editor LSP servers at this point. The context-menu action for references
uses the existing async result window.

Validation: a headless right-click check opened the menu from blank editor
space. Formatting, strict workspace Clippy, and the full workspace test suite
passed with local socket permission. The installed or running GUI was not
replaced by these local changes.

## IDE Phase 3 editor tabs and symbol rename (2026-10-14)

Top-level tabs now persist a pinned flag and a bounded recent
tab order. The strip has a recent-tab menu, and bulk close preserves pinned
groups. The native editor retains its separate file bookmark list. Rust and
Python LSP rename uses a review window and explicit Apply. It rejects dirty
open buffers, changed document versions, unsupported resource operations,
overlapping or invalid UTF-16 ranges, symlinks, paths outside the project,
oversized edits, and files changed since preview. Replacements are staged
beside their targets, with rollback copies for a later failure.

Validation: `cargo fmt --all`, `cargo check --workspace --all-targets
--all-features --locked`, strict workspace Clippy, and the full workspace
test suite passed locally (669 app tests, 141 native-editor tests, plus other
workspace suites). Focused tests covered layout persistence and pinned bulk
close, LSP rename request/response dispatch, text-edit parsing, UTF-16
multi-file application, stale file rejection, overlap/out-of-project
rejection, and symlink rejection. The tests used isolated temporary files.
The apply window makes affected native buffers read-only; a focused view test
checks that typing cannot change such a buffer.
The native `workspace-tabs` fixture passed after pinning its classic-mode
preference. It exercised Pin and Unpin in the real tab context menu and saved
the pinned flag. The new isolated `native-rename` fixture opened a Rust file
in the native editor, reached a two-file rust-analyzer preview, confirmed that
preview alone left both files unchanged, then applied the change through the
editor context menu. Its captures were inspected: the pinned-tab marker and
the two-file diff preview rendered in the quiet native GUI. Orca desktop
inspection was unavailable because `orca open` timed out; the user's running
or installed app was not replaced or checked. No deployment or release was
performed.

The preview-only fixture also restarted the GUI with its native editor tab
restored, then used F2 to reopen Rename. That exposed and fixed stale terminal
input ownership: clicking the source now selects the native editor as the
input target. The final restart-and-apply fixture passed against two files.

## Explorer reveal of focused file (2026-10-14)

Explorer has a Locate button in its shared toolbar. It is enabled for a
focused local editor, image, HTML file, diff, or blame pane when that file is
under the current Explorer directory or selected project root. It is disabled
for a shell, URL, player, or file outside both roots. A click switches to
Names, clears the Explorer query, opens the file's parent folders, and requests
a scroll to its row. The clicked sidebar gets the root override; ignored
ancestors and the target remain visible while that file stays focused.

Validation: focused tests passed for nested ignored paths, search reset,
ancestor expansion, scroll request, disabled shell/outside-project cases, and
cache refresh. The isolated `cargo xtask gui native-rename` fixture clicked
the enabled Locate button after Apply and observed its active state; its
capture showed the one-row toolbar and selected file row. Formatting, strict
Clippy, and the full workspace suite passed locally. The installed or running
app was not replaced.

## IDE Phase 4 Search Everywhere (2026-10-14)

The header search and `Command+P` open one fuzzy list for visible project
files, open-editor and language-server symbols, projects, live sessions,
waiting agents, actions, and Settings sections. File scanning stays in a
background worker and gives each project a share of the file limit. Symbol
queries use active Rust/Python language servers; stale replies are discarded.
Results show their kind and location. File and symbol selection switches to
the owning project before opening the file.

Validation: focused tests cover file-index fairness and generated-directory
filtering, workspace-symbol request and response handling, fuzzy settings and
action search, waiting-agent results, and cross-project file and symbol
routing. Formatting, strict Clippy, the full workspace suite, and the isolated
`native-rename` GUI fixture passed locally. The fixture searched for a renamed
Rust symbol and captured its Search Everywhere result. The running or
installed app was not replaced.

The native editor Hover window now renders Markdown answers through the
existing CommonMark viewer. The parser keeps the server's Markdown/plain-text
kind and wraps LSP language strings as code blocks. Plain-text answers stay
plain text. The isolated `native-rename` fixture also captures the Hover
window after the symbol rename. Its capture shows highlighted Rust code with
no visible Markdown fence markers.

## Native fixture baseline for the IDE-mode default (2026-10-15)

The release gate failed twice. The `windows-clippy` step could not compile the
app for `x86_64-pc-windows-msvc`: `AgentsTab` was imported only for macOS and
tests, but the IDE stripe code that sets `preferences.agents_tab` is
cross-platform, and `open_problems` inherited the menu-bar `cfg` written for
`focus_window_from_menu` while the status bar calls it on every platform.

With that fixed, `cargo xtask gui all` failed 12 of 21 cases: `smoke`,
`scrolling-bounded`, `split-file-opening`, `markdown`, `project-sidebar`,
`inline-rename`, `editor-lifecycle`, `file-close`, `focus-editor-close`,
`ui-cleanup`, `control`, and `hover-menu`. Fresh preferences default to IDE
mode, which moves shells into the bottom strip before a scripted target is
painted, while the native fixtures assert classic top-level tabs. The harness
`setup()` now pins `{"version": 2, "ide_mode": false}` before the first GUI
capture, the same rule `workspace_tabs` applied by hand; a fixture that needs
IDE mode can write its own preferences afterwards. The `smoke` fixture no
longer compares `ide_strip_docks`: it hides a sidebar, so the IDE terminal
strip's painted dock rects legitimately move, and dock geometry is not a user
preference.

Validation: `cargo xtask gui all` (21 cases), `cargo fmt --all --check`,
strict workspace Clippy for the host and for `x86_64-pc-windows-msvc`, and the
xtask test suite passed locally. The running or installed app was not
replaced.

## Release flow rebuilds and controller delivery (2026-10-15)

The host stage compiled the same crates five times per run: `lint` (check),
`build`, `clippy`, the default-feature binaries, and the test-support binaries,
plus the release build inside `package` and a second target for
`windows-clippy`. Every run paid for all of them again, because the validated
source was exported into a new random temporary directory each time
(`terminator-release-XXXX/source`) and cargo keys path-dependency fingerprints
on the absolute path: each run rebuilt every workspace and vendored crate, even
when nothing had changed.

- The host check list drops `lint`. `clippy --workspace --all-targets
  --all-features -- -D warnings` type-checks everything `cargo check` does.
  Measured locally, `check` after `clippy` is a no-op (0.12 s) while `clippy`
  after `check` recompiles the crate (1.25 s).
- The export lives at a fixed path derived from the repository
  (`<temp>/terminator-release-source-<hash>`), and a marker next to it records
  the index tree, the tagged version, and the validated tree. A retry of the
  same index tree reuses the export, so the source path and the file times stay
  unchanged and cargo skips its work; a different tree, a missing export, or a
  dirty export re-exports from scratch. The export stays outside the repository
  because a nested copy of the workspace leaves its excluded vendored crates
  without a workspace root.
- The fixture action runner waits for its pending actions before it takes the
  capture, so a late frame under parallel fixtures cannot drop a scripted
  action and read as a missing step.
- The `test` step no longer compiles rustdoc test harnesses. The workspace has
  no doc examples, so `cargo test --workspace --all-features --locked --doc`
  built seven harnesses and ran zero tests. `cargo test --doc` and
  `scripts/test.sh` (plain `cargo test`) still cover doc examples on demand.
- `control` no longer fails on a wrapped proof. The split it creates lands in a
  tiny pane (16 columns), so both the echoed command and the printed marker
  wrap mid-word, and the fixture searched the history for the literal marker
  and timed out after 15 s even though the text arrived. The check now compares
  the history without whitespace, and the send splits its marker across shell
  quotes, so the echoed command cannot match and only the command output proves
  delivery. The fixture also re-sends while its proof is missing. Its window
  bounds the GUI round trips; the delivery check talks to the daemon only.
- `ctl send` reads the frames the daemon streams back before it closes the
  connection, so a close cannot reset the socket with the input frame still
  unread. The daemon streams this session's output on that connection and never
  acknowledges an input frame on its own.

Validation: `cargo xtask release --check-only --skip-windows --skip-linux`
compiled 51.0 s of work on the first run and 0.4 s of compiler checks on a retry
of the same tree (no `Compiling` or `Checking` line). Unit tests
`a_retry_of_the_same_tree_reuses_the_exported_source` and
`a_changed_export_is_not_reused` cover the reuse and the fallback. The Linux
stage reproduced the controller failure before the fix and passed after it;
`control` then passed 66 consecutive runs with six parallel fixtures, and
`cargo xtask gui all` passed against the release target directory. Formatting,
strict workspace Clippy, and the xtask suite passed locally. The Windows
runner still extracts each run into a fresh remote directory, so its path
dependencies rebuild every run.

## Release cache scope and parallel builds (2026-10-15)

Release run `38716932282` started the package jobs only after Windows checks
finished. The Windows checks and Linux/macOS package jobs each logged `No cache
found`. The Linux x86-64 package job spent about 6 minutes 38 seconds in the
release Cargo build. Cache inventory was 10.4 GB against a 10 GB repository
limit, with older release caches under tag refs and current caches under
`master`.

The release helper now dispatches on `master` with the already pushed tag as an
input; preparation rejects a tag that differs from the selected commit. Package
jobs and checks start after preparation, while draft upload still requires
checks, all native builds, and macOS assembly. Only the checks job saves the
shared development cache; E2E and native GUI jobs restore it. Failed checks can
save compiled dependencies, and Rust cache writes occur only on `master`.

Local validation: 42 focused `xtask` release tests, `cargo fmt --all --check`,
`git diff --check`, and YAML parsing plus release dependency graph assertions
passed. No hosted run with these workflow changes has completed yet.

## Native editor: wrap, vimrc, caret, and Darcula (2026-10-17)

`~/.vimrc` is read once per process and only `set`/`setlocal` names the
engine implements are applied (`wrap`/`nowrap`, `ic`/`noic`); mappings,
plugins, and unknown options are ignored. `:set` now accepts the same names
at runtime, and `ignorecase` reaches `/`, `n`, `N`, and `:s`, with `&` in a
substitute splicing the text as written in the buffer. Source wrapping stays
the per-type default (Markdown wraps, code does not) unless the vimrc or
`:set` overrides it.

The block caret now paints in the text color with the covered glyph in the
window fill instead of the muted selection blue (`#214283`).
`crates/native_edit/assets/Darcula.tmTheme` replaces the Nord theme for dark
mode, so syntax colors match the IntelliJ chrome: keyword `#CC7832`,
function `#FFC66D`, string `#6A8759`, number `#6897BB`, comment `#808080`,
plain text `#A9B7C6`.

`:split`/`:vsplit`/`:tabnew` now split at the focused leaf when the issuing
copy is missing instead of dropping the request, and each split pane gets
its own widget/focus id (`path#surface.node`) so a second view does not
inherit the first pane's scroll offset or keyboard focus. Unit tests cover
vimrc parsing, `:set` state, ignorecase search/substitute, the
render-to-effect path for `:split`, `:tabnew`, and `:set wrap`, plus
main-dock splits and `:tabnew` placement. `cargo test -p
terminator-native-edit` (153 tests), `cargo test -p terminator --lib` (620
tests), and strict Clippy for both crates passed.

## 2026-10-18: Native Git hunk controls

Added Previous/Next (F7/Shift+F7), a selected-change counter and outline,
clickable change markers, per-hunk Stage/Unstage, confirmed Discard, Undo,
context expansion/collapse, and Open at line (F4 or double-click).
The approved AGENTS.md exception applies to explicit native controls only.
Neovim review snapshots remain read-only.

Validation on macOS:

- `cargo test -p terminator --lib --all-features --locked --quiet`:
  702 passed, 4 ignored. Regressions cover independent hunks, stale file/index
  snapshots, Undo after newer edits, added/deleted files, quoted Unicode paths,
  CRLF/missing final newline, context ranges, and long-file jumps in both views.
- `cargo clippy --workspace --all-targets --all-features --locked -- -D warnings`:
  passed.
- `cargo build --workspace --bins --examples --features terminator/test-support --locked`:
  passed. The debug linker reported a large unwind-table warning.
- `cargo xtask gui diff-hunks`: passed with the native Glow renderer at 1x.
  The isolated fixture verifies the exact index after staging the middle hunk,
  disk content after discarding another hunk, and restoration with Undo. It
  exercises split view, markers, and context expansion/collapse, and verifies
  that no extra PTY was created. Capture and action log:
  `target/validation/native/diff-hunks/diff-hunks.{png,log}`.

Undo keeps at most sixteen actions per open diff tab and is not saved across
GUI restarts. Linux rendering and installed-app replacement were not performed.

## 2026-10-18: Missing old-owner files and relevant Installation entries

The debug catalog still registered a running 0.116.0 owner whose runtime auth
file and saved database path were missing. Its heartbeat error propagated to
the GUI, and the missing saved store also blocked aggregate snapshots.
Both clients now tolerate unavailable non-active owners while retaining their
health diagnostics. Active-owner failures and explicit history-clear failures
remain errors. The Installation list hides empty retired/prepared/draining
entries, keeps live/current/error entries, and labels an unreadable count as
unavailable.

Validation:

- Core tests: 136 passed, including both synchronous and async heartbeat
  delivery, active-owner failure, explicit history-clear failure, missing old
  store fallback, and active-store failure.
- The full workspace test suite passed with all features. The app suite then
  passed with 703 tests and 4 ignored after adding the Installation rendering
  regression; the final unavailable-count label passed that focused regression.
- Workspace Clippy with all targets/features and `-D warnings` passed.
- The rebuilt `terminator-hook ctl list` successfully read the same
  `/tmp/terminator-ux` catalog that had failed before the fix. It returned the
  active owner, three projects, and one live session record.
- No running GUI or daemon was restarted, and no missing authentication or
  database files were recreated. The installed app still needs the new GUI
  build to display these changes.

## 2026-10-18: Reuse existing file and Git views

Repeated file opens now focus the existing top-level tab and split leaf, or
reveal its floating window. GUI open completions reuse native editor buffers,
image previews, and browser identities. Ordinary daemon editors reuse their
live session. Native Git views keep staged and working comparisons separate;
Neovim review requests serialize matching opens and use private comparison
metadata to reuse the correct live review session. Explicit native splits and
`:tabnew` still create additional views.

Validation:

- App tests with all features: 709 passed, 4 ignored. Six file-reuse regressions
  cover focused split leaves, queued opens, dirty-buffer retention, image/HTML
  identities, staged/working separation, floating windows, explicit splits,
  and ordinary daemon editors. All six passed again after the final deferred
  focus routing change.
- Workspace Clippy with all targets/features and `-D warnings` passed.
- Workspace binaries/examples built with `terminator/test-support`.
- `sh scripts/run-built-xtask.sh gui file-reuse`: passed. Native Explorer/Git
  clicks produced one native editor and one diff view, retained three total
  top-level tabs including the original shell, and created no extra sessions.
- `sh scripts/run-built-xtask.sh gui reviews`: passed, including reopening a
  Neovim review without creating or replacing its live session. Captures are
  under `target/validation/native/file-reuse/` and
  `target/validation/native/reviews/`.

The IntelliJ-style connected change bands, revised comparison headers and
toolbar grouping were researched as a follow-up plan, not implemented here.
The installed GUI was not replaced.

## 2026-10-18: Connected diff layout and syntax coverage

Implemented connected from/to change bands, blue replacement highlights,
green additions, red deletions, separate version/path headers, one compact
toolbar, contextual gutter actions, and individually expandable unchanged
gaps. The exact snapshot text and mutation hunk ranges remain unchanged by
context expansion.

The editor and native diff now share the existing 220-grammar two-face bundle.
JSONC comments/strings were verified, as were common HTML, CSS/SCSS, SQL,
Dockerfile, Makefile, GraphQL, Lua, Ruby, PHP, Swift, Kotlin, C#, Terraform,
XML, dotenv and Vue mappings. Svelte, Zig and Solidity resolve to bundled
grammars; Astro, MDX and JSON5 still resolve to plain text. Native highlighting
still falls back to plain text above its existing 256 KiB limit.

Structure remains server-backed for the main native editor's Rust, Python,
JavaScript and TypeScript files. It now identifies the file, unsupported file
types, missing/starting servers, and symbol count instead of presenting all
empty cases as indexing. No fallback outline parser was added.

Validation: 711 app tests passed (4 ignored), 156 native-editor tests passed,
and workspace Clippy passed with all targets/features and warnings denied.
The native `diff-hunks` check passed with a one-to-three-line replacement and
a deletion, exercising stage, discard/undo, view selection and gap expansion.
The native `file-reuse` check also passed. Capture:
`target/validation/native/diff-hunks/diff-hunks.png`.
The final local workspace build passed after a header-spacing/path-label
correction; that small correction was not recaptured. The installed app was
not replaced.


## 2026-10-19: Markdown line breaks

The preview now preserves source newlines and HTML `br` tags. The HTML
conversion previously emitted soft breaks, which the viewer displayed as
spaces. Break tags now produce text newline entities so Markdown table
rows remain intact. A local patch to egui_commonmark 0.25.0 allows table
header and body cells to wrap explicit newlines without splitting words.
See `vendor/egui_commonmark/UPSTREAM.md`.

Validation: `cargo test -p terminator --lib markdown::markdown_tests --locked`
passed all 14 tests. The rendering regression checks egui text row positions
for LF/CRLF, HTML break variants, repeated breaks, HTML paragraphs, table
headers and body cells, lists, quotes, and existing Markdown hard breaks.
A separate check preserves inline/fenced/indented code and table cell counts.
The table rendering check failed against the upstream cell layout and passed
with the local patch. Formatting and diff whitespace checks passed. Compiler
warnings remain in unrelated app code and upstream optional-feature code.
These are local parser and headless rendering checks. The installed GUI was
not rebuilt or tested on the desktop.


## 2026-10-19: Ordered list number alignment

Confirmed a first-line baseline mismatch: with a 32-point control height,
`1. Alpha` placed the number baseline at 33.1875 and the text at 40 points.
The item content inherited interaction height from `horizontal_wrapped`.
Setting its row height to the body text height aligns it with the marker.
The number gutter and painting remain unchanged.

The new baseline regression failed with the original layout and passed with
the fix. It checks plain, bold, inline-code, wrapped, explicit line-break,
loose, nested, and two-digit list items over three frames. All 15 Markdown
tests passed with temporary socket access outside the sandbox. Formatting
and diff whitespace checks passed. The installed GUI was not rebuilt or
checked on the desktop.

## 2026-10-19: Vendored Markdown feature warnings

The internal scrollable renderer now shares its public entry point's
`pulldown_cmark` feature gate. Scroll-only types use qualified paths.
`cargo check -p egui_commonmark --locked` and
`cargo check -p terminator --features egui_commonmark/pulldown_cmark --locked`
both passed without warnings. Rust formatting and diff whitespace checks
passed. No running GUI or daemon was changed.


## 2026-10-19: Preserve extra empty lines in Markdown previews

The earlier line-break checks did not verify spacing from repeated empty
lines. A rendering probe confirmed that two, three, and four source newlines
between paragraphs all produced the same vertical gap. The new spacing
regression reproduced that failure with gaps of 38 points in all three cases.

The vendored renderer now adds hard-break events for extra empty source lines
between parsed blocks, preserving source offsets and the parsed block tree.
The regression checks increasing visible gaps for LF/CRLF paragraphs,
headings, list items, quotes, code-block boundaries, and repeated HTML breaks.
It fails with the previous parser stream and passes with the new stream.
All 16 Markdown tests passed with temporary socket access outside the sandbox.
Formatting and diff whitespace checks passed. These are headless rendering
checks; the user's desktop example has not been reproduced directly.
`cargo build -p terminator --bin terminator --locked` passed and refreshed
the local development GUI binary. No running GUI or daemon was restarted.


## 2026-10-19: Shell syntax highlighting

The native editor already selected the bundled Bash grammar for `.sh`, but
passed lines without their terminators to the newline-aware syntax set.
A direct probe showed that a shell shebang caused the entire following script
to retain comment color. Parsing now keeps line endings and clips LF from
view spans. Empty and trailing rows retain their existing indexing.
`.ksh` now resolves to the existing shell grammar in both the editor and Git
diff detection. No syntax package or grammar was added.

All 159 native-editor unit tests passed, including LF/CRLF shell comments,
shebangs, heredoc termination, Unicode span bounds, both themes, and files
without a final newline. Focused Clippy passed for all native-editor targets
with warnings denied; formatting and diff whitespace checks passed.

A current syntax inventory confirmed 220 bundled grammars. JSON5, Astro, MDX,
and Justfile still resolve to plain text. Fish, PowerShell, Nix, Terraform,
CSV/TSV, Git ignore/config, and EditorConfig already resolve to grammars.
These are syntax selection and span checks; desktop rendering remains
unverified for this change.
The local GUI build (`cargo build -p terminator --bin terminator --locked`)
passed. No running GUI or daemon was restarted.


## 2026-10-19: Retry CloudKit ticket validation in macOS release assembly

Release run `39275449254`, job `118141972065` (`assemble-macos`), failed at
commit `2ca50018173d3bfe5c5526cd5c23d3eab02560ae`. Apple accepted both the app
and DMG notarization submissions. Stapling succeeded, but the final DMG
`xcrun stapler validate` lost its connection to Apple CloudKit and exited 68.
The workflow already retried error 68 during stapling, but validation ran once.

The shared helper now accepts `staple` or `validate`. Both operations use the
existing five-attempt limit and 15/30/45/60-second delays for error 68 on both
artifacts. Other errors and retry exhaustion still fail the signing step.
All notarization, signature, Gatekeeper, and validation checks remain required.

Validation: the complete signing step passed `bash -n` and ShellCheck.
Ruby YAML parsing and `git diff --check` passed. Twenty isolated Bash fixture
cases covered both operations and artifact paths with spaces: immediate
success, transient recovery, five failed attempts, permanent failure, and
transient then permanent failure. Mocked sleeps verified the existing delays;
no Apple service or signing credential was used. All four workflow calls use
the helper. The hosted release was not rerun or published. A failed-job rerun
would still use the original workflow revision; this source change needs a
new run after it is committed and pushed.

## 2026-10-20: Native editor visual block input

Control-V now reaches visual block mode on macOS, where Control and Command
are separate modifiers. Command-V remains paste. Control-Q also selects a
block when the platform reserves Control-V for paste. A clipboard event sent
with a block-selection key does not insert text. Delete removes the selected
rectangle, as do the existing `d` and `x` actions.

Validation: all 161 native-editor tests passed. Headless egui input checks
covered Control-V and Control-Q with macOS and Linux modifier forms, rectangle
selection, `I`, `A`, `c`, Delete, and one-step undo. A separate check covered
Command-V paste and suppression of a clipboard echo during block selection.
Focused Clippy with warnings denied, workspace formatting, and diff whitespace
checks passed. Desktop input and rendering were not tested. No running GUI or
daemon was restarted.

## 2026-10-20: Native editor selection indentation

Tab now indents selected lines by four spaces in Visual, Visual Line, and
Visual Block modes. Shift-Tab removes up to four leading spaces or one leading
tab. Selection indentation also works with Vim disabled; `>` and `<` provide
Vim Visual aliases. Selection stays active and each shift is one undo step.
The stable source focus ID is registered as a widget each frame, with Tab,
arrows, and Escape reserved for editor input. Insert-mode Tab still inserts
a literal tab. Indentation does not support dot repeat.

Validation: all 164 native-editor tests passed. Headless egui checks covered
wrapped Markdown with Vim enabled and disabled, all three selection modes,
reverse selections, Tab/Shift-Tab, focus retention, undo/redo, and Insert Tab.
An engine check covered tabs, partial space indents, blank lines, and Unicode.
Focused Clippy with warnings denied, workspace formatting, and diff whitespace
checks passed. Desktop behavior remains unverified; the GUI was not rebuilt
or restarted.

## 2026-10-20: Linux release idle-close connection failure

The local release log `.artifacts/releases/run-YCsAtA/linux/run.log` reports
`failed to fill whole buffer` for Bash and Fish in `xtask idle-close`. Build,
Clippy, and coverage tests completed before that failure. The original log
has no request context, so the exact failing RPC cannot be established from
that log alone. Five isolated retries passed before the production change.

Source inspection found a shutdown reply race: the request handler sets the
shutdown flag and wakes the main loop before writing its response. The main
thread could complete cleanup and exit before that write. It now waits for
accepted connection handlers to finish, with a three-second bound for stalled
clients. Fixture restart and attach errors now include operation context.
The integration suite checks 32 consecutive acknowledged daemon restarts.

Validation used the cached release image on native Linux ARM64, with temporary
fixture state. The current daemon, hook, and xtask were built from this working
tree. `xtask integration` and `xtask idle-close` passed concurrently, matching
the release scheduling; all Bash, Fish, zsh, sh, and prompt-framework cases
passed. The 32 restart checks and the existing eight concurrent creation/idle
shutdown cases passed. Linux daemon and xtask unit tests passed (53 and 68).
Focused Clippy with warnings denied passed on Linux and macOS. Workspace
formatting and diff whitespace checks passed. The full release, GUI fixtures,
packaging, and publishing were not rerun. Existing user sessions were untouched.


## 2026-10-20: Native diff click crash and local editing

The saved GUI crash report `terminator-1791927437.log` reports an AccessKit
panic: the focused ID is absent from the node list. The diff body requested
focus on a synthetic ID without a widget or accessibility node. That request
is removed. An egui regression clicks text in both layouts and checks that
accessibility focus names an existing node.

Diff text now supports selection and copy. Double-click selects a word;
F4 and Open still open the source editor. Pencil opens complete snapshots
with separate text selections. Only the working-tree side accepts edits.
Save checks disk, HEAD and index through the existing ordered mutation worker;
Undo restores the prior working file. Failed saves keep the draft, and closing
a pane, workspace tab or app cannot discard unsaved diff edits.

Validation: 50 focused diff tests passed with test-support enabled. Workspace
binaries built with test-support. App and xtask Clippy passed for all targets
with warnings denied. The isolated native `xtask gui diff-hunks` fixture passed:
copying the complete index snapshot and edited local text, saving, Undo, hunk
staging/discard/navigation, unchanged session count, and surviving shell PID.
The fixture captures copy commands without changing the system clipboard.
Its screenshot and log are under `target/validation/native/diff-hunks/`.
The screenshot was inspected. The installed GUI was not replaced or restarted;
existing user sessions were untouched.


## 2026-10-20: Accessibility focus audit and recovery

The focus audit found two more missing accessibility nodes: the native source
editor's stable keyboard target and the terminal widget. Both registered egui
interactions but did not supply WidgetInfo. They now register labeled nodes
before requesting focus. The nodes do not contain source or terminal text.
Other app focus requests target standard text fields or the source editor;
loading, Markdown preview, or a view change can still leave a deferred target
absent during a frame.

The vendored egui-winit adapter now checks the focus target in egui's complete
accessibility update. If that node is absent and the root exists, it logs a
warning and uses the root before handing the update to AccessKit. Updates
without tree metadata remain unchanged. This prevents this specific malformed
focus state from reaching the consumer. It does not catch arbitrary panics or
resume a partially changed accessibility tree. Fatal main-thread panic policy
remains unchanged.

Five focused accessibility checks passed: native source, terminal, diff,
missing-target fallback, and valid/incremental target preservation. App,
native editor, egui-winit and egui_term Clippy passed with warnings denied.
The rebuilt test GUI passed the isolated native `file-reuse` fixture for
source, diff and terminal views. Formatting and diff whitespace checks passed.
The installed GUI was not replaced or restarted. No live user sessions were
stopped. Screen-reader interaction and deliberate native window-focus changes
were not tested.


## VNC port and display fields (2026-10-26)

The direct connection and saved-host forms have linked Port and Display fields.
New forms use port 5966 and display 66. Saved profiles retain their port;
ports below 5900 have no display number. Invalid display input clears the port
so existing port validation prevents a connection.

`cargo test -p terminator --lib vnc --locked` passed all 18 selected tests,
including conversion bounds, defaults, and saved-port preservation.
The compiler reported 12 warnings in unchanged files. Formatting and diff
whitespace checks passed. Native rendering and remote connections were not
tested. The running GUI was not rebuilt or restarted.


## VNC and SSH review fixes (2026-10-26)

Six source issues were corrected. Retry delay discards queued events and stops
only when the input channel closes. Large VNC responses use the existing opt-in
chunk transport, with each IPC message below 8 MiB and a 256 MiB assembled
response limit. Both synchronous and asynchronous readers accept chunked VNC
frames; clients that do not opt in still receive ordinary frames or a size
error. VNC connections accept SSH project IDs. Host fields reject embedded
ports and schemes, so the visible Port and Display fields control the endpoint.

Credential replacement verifies the new store write before removing the old
endpoint entry. Save or removal failures roll back the new entry and retain
the previous profile. Tests use an in-memory credential store, including a
write followed by verification failure; no user keychain entries were changed.
Entries orphaned before this fix cannot be identified from the current profile
alone. Remote Markdown snapshots use the shared 2 MiB preview limit. Local
native editing retains its 1 MiB limit and remote snapshots remain read-only.

`cargo test --workspace --all-features --locked` passed 1,292 tests, with five
ignored. Regression checks cover queued retry events and disconnect, large
VNC response delivery through synchronous and async transports, legacy size
errors, credential replacement and rollback, host validation including IPv6,
SSH project identity, and the exact Markdown size bounds.

Strict workspace Clippy passed for all targets and features with warnings
denied. Formatting and diff whitespace checks passed.

No live VNC, SSH, Perforce, or OS credential-store checks were run for this
change. Native desktop rendering was not checked. The installed GUI and live
daemon were not replaced or restarted.


## Linux release GUI action timing (2026-10-26)

The archived `run-I20apM/linux/run.log` failed in `ui-cleanup`, after the
Settings action and before the Terminal & Editor section action. The fixture
driver used only absolute action timestamps. Late rendering could therefore
compress already-due menu and view transitions onto consecutive frames.
The driver now keeps the planned interval from the previous action's actual
execution time, while retaining each action's original earliest timestamp.
Equal-time actions and appended dynamic scripts remain supported. This change
is restricted to test-support code; no production input handling changed.

Seven focused diagnostics tests passed, including delayed action timing,
on-time/equal-time schedules, stale targets, disabled controls, sizing passes,
desktop input isolation, and capture after the final layout pass. Strict
workspace Clippy passed for all targets and features with warnings denied.
Formatting and diff whitespace checks passed.

The current source was built offline in the cached release image
`terminator-release-check:config-5eee29427d5eca419665ff9dac4ef083da377cf4cc9ac3fd9366b7a34fdd2b07`
on Linux ARM64. All 23 native GUI cases passed with eight workers under Xvfb,
Openbox, and Glow, matching the failed run's GUI concurrency. `ui-cleanup`
completed all scripted Settings actions; its captured Terminal & Editor view
was inspected. Logs and captures are in
`/private/tmp/terminator-linux-ui-iJz4Fk/`. The archived release artifacts were
not edited. Coverage, packaging, publication, and the complete release pipeline
were not rerun. The installed GUI and live user sessions were not changed.

## SSH hosts: Properties, import, settings (2026-10-29)

Added `UpdateRemoteProject` and `last_connected` (`ssh-edit-v1`), Settings → SSH
(`ssh-settings-v1`), main-pane SSH host Properties and import pages, collapsible
Hosts groups, recent-first sort, a filter that connects to typed
`user@host:port`, and one fix button per classified SSH error.

Unit tests cover the edit rules (rename keeps layout and last connection; a
new host needs an idle project and returns the old SSH options; duplicates and
unknown ids are refused), tuning options and validation, recent-first sorting
and typed-target parsing. Workspace Clippy (all targets and features, warnings
denied), the sarah limits and all workspace tests passed, except
`release::tests::windows_failure_still_collects_artifacts` in xtask, which
fails at a `git push` to its temporary fixture remote in this worktree and uses
no changed code. The GUI was not launched and no native fixture or live SSH
host was exercised.

## UI polish: flush panes and visible defects (2026-11-01)

Compared `cargo xtask gui launch` captures before and after on macOS (Glow, 1x).
The project name now shows once, in the toolbar switcher. The sidebar header
keeps it only when the toolbar has no room. The Markdown code-block copy glyph
renders from the bundled Noto Sans Symbols 2 subset instead of a system
missing-glyph box. Narrow session rows keep the full label and drop the status
word. Split panes are flush with a 1px border-color splitter. The pane outline
fades out after the focus flash. The inactive pane title is muted.

New unit tests: `markdown_code_block_copy_glyphs_render_from_bundled_fonts`,
`narrow_session_row_keeps_the_label_and_drops_the_status_word`,
`project_name_stays_in_the_sidebar_header_when_the_toolbar_has_no_room`. Each
failed before its fix. App and core tests, workspace Clippy (all targets and
features, warnings denied) and the sarah limits passed. `cargo xtask gui all`
passed every case except `scrolling-bounded` under five workers. That case then
passed twice when run alone. Saved themes keep their explicit
`pane_divider_width`; only the default IntelliJ preset changed from 8 to 1.

## Release checks in the current checkout (2026-11-01)

Removed the local release source export and the host `release-target` override.
Host checks now use the current checkout, the normal Cargo target directory,
and inherited compiler-cache settings. Release validation bumps the version in
place and restores its own version edits on failure without overwriting
concurrent edits. Check-only runs keep the current version and file timestamps.
Source, branch, staged-tree, and committed-tree checks still stop publication
when the tested source changes. Linux reads the checkout through a read-only
mount, with separate Linux build output and access to linked-worktree Git
metadata. Windows transfers only a Git source archive, excluding local Git
settings and ignored output.

`cargo test -p xtask --locked release::tests` passed all 47 release tests.
`cargo clippy -p xtask --all-targets --locked -- -D warnings` passed.
Formatting and whitespace checks passed. Regressions cover source identity,
timestamp preservation, cache inheritance, failure rollback, concurrent edits,
dirty/untracked content changes, linked-worktree mounts, and source-only Windows
archives. Test repositories disable the user's global Git filesystem monitor
to avoid unrelated IPC failures in temporary fixtures.

A native ARM64 Docker smoke check read the checkout's Git status through the
read-only mount; Cargo metadata resolved `/src` as the workspace and `/build`
as its target directory. Full release checks, live Windows execution, GUI
fixtures, and a before/after release timing comparison were not run. No real
release was committed, tagged, pushed, or dispatched.

## JetBrains Islands Dark defaults (2026-11-02)

Colors come from the JetBrains `intellij-community` sources:
`themes/islands/ManyIslandsDark.theme.json`, `IslandSchemeDark.xml`, and the
expUI `sourceRoot`/`testRoot`/`excludeRoot` dark node icons.

- `AppearanceConfig::islands_dark()` is the new default (editor `#191A1C`,
  tool windows `#212326`, selection `#2A4371`, Islands file-status colors).
  Settings lists it first; IntelliJ dark, High contrast, Terminator dark, and
  IntelliJ light stay as presets. Saved themes keep their explicit colors.
- `IslandsDark.tmTheme` replaces `Darcula.tmTheme`: keyword `#CF8E6D`,
  string `#6AAB73`, number `#2AACB8`, function `#56A8F5`, field `#C77DBB`,
  attribute `#B3AE60`, comment `#7A7E85`, doc comment `#5F826B` italic. User
  types and enum variants keep the plain `#BCBEC4` (variants italic);
  primitives take the keyword color.
- Explorer folders: `src`/`lib`/`source` blue, test roots green on a faint
  green row, ignored and build-output folders orange on a faint orange row.
- Dark popups and menus lift one layer above the editor (`#26282C` on Islands)
  with a `#33353B`-class border. Completion rows show the kind badge (shared
  with the Structure view), the typed prefix in popup blue `#538AF9`, the
  detail right-aligned, and a key-hint footer. Find Usages uses the popup frame
  with muted line numbers and syntax-colored previews.

Not included: the Islands gap/rounded-island panel geometry; panels stay flush
as before.

`cargo fmt --all --check`, `cargo clippy --workspace --all-targets
--all-features -- -D warnings`, `sh scripts/check.sh sarah`, and
`cargo test --workspace --all-features --locked` were run on this branch. No
native GUI fixture or screenshot comparison was run.

## Review fixes: Ctrl-6, vim navigation, robustness, performance (2026-11-06)

Branch `review-fixes` (commits `d923629`..`9591b8b`).

- Unit and fixture tests cover: terminal Ctrl-6/Ctrl-2/Ctrl-Space/Ctrl-/
  control characters; `gf`/Ctrl-^ stacking in the focused pane and reusing an
  open tab; `:e#`, `:e`, `:e!`, `:e newfile` (empty buffer, first save creates
  it); Ctrl-O/Ctrl-I handing over to Back/Forward; Ctrl-W pane keys; `:wa`,
  `:bn`, `:bp`, `:bd`, `:ls`, `:vs file`, `:tabe file`, `E492`; status-bar info
  expiry; history pruning with a hand-deleted file; newer-version state kept
  without quarantine; draining generation with an unreadable workspace; PTY
  reader panic guard; in-place save shrink with no safety copy left; Git panel
  row culling keeps the scroll range (tree and list); problem-count cache;
  one queued Wakeup per terminal; hidden-terminal retention order; merged
  cell backgrounds under text; search-row column table; one-edit editor row
  relayout equals a full layout (with and without wrap); virtualized Markdown
  preview keeps its scroll height (within one 10 px item gap) and paints the
  end; incremental tree-sitter highlighting equals `tree_sitter_highlight`
  for Rust, Python and JavaScript across edits.
- `cargo xtask integration` passed. One earlier run hung in
  `regressions::daemon::stalled_attachment` and a second had two daemon
  startup timeouts (`shutdown_reply`, `missing_helper_health`) while another
  build ran in parallel; the third run passed every case.
- Native GUI: `cargo xtask gui smoke --sessions 50 --seconds 5`,
  `cargo xtask gui editor-lifecycle` and `cargo xtask gui workspace-tabs`
  passed (captures in `target/validation/native/`).
- `cargo fmt --all --check`, `cargo clippy --workspace --all-targets
  --all-features -- -D warnings`, `sh scripts/check.sh sarah` and
  `cargo test --workspace --all-features --locked` were run. The one failing
  test, `appearance::scale_tests`, comes from uncommitted work of another
  session (`workspace_ui/viewer/terminal_pane.rs:57`), not from this branch.

Not verified by hand: Ctrl-6 in a real Neovim terminal and in the native
editor on macOS (Mission Control "Switch to Desktop 6" can take Ctrl-6 first).

## Agent UX: state pills, New task, Resume, ctl agents/wait, All changes, Ask agent, init command, tab groups (2026-11-06)

Branch `feat/agent-ux` (not committed at the time of this record).

- Unit and fixture tests cover: post-create input waits for the backend and
  for a prompt (`post_create_input_waits_for_backend_attach`); session row
  state text and the joined Agents summary; New task types the agent command
  without Enter and opens the Browser URL
  (`new_task_types_agent_command_without_enter`); Resume conversation creates
  a terminal in the session folder with the quoted resume command and Enter
  (`resume_button_runs_resume_in_session_cwd`); `ctl wait` state matching and
  ended sessions, `ctl agents` rows; layout v11 round trip and v12 rejection;
  Show All Changes opens one tab and loads each visible file; Ask agent text
  and the no-agent case; init command validation and editor skip (daemon);
  tab-group activity label, session move and tab reorder; the tab-group
  double-click rename still works with the new drag source.
- `cargo fmt --all --check`, `cargo clippy --workspace --all-targets
  --all-features -- -D warnings`, `sh scripts/check.sh sarah` and
  `cargo test --workspace --all-features --locked` passed (GUI crate 1518
  passed, 5 ignored). The `terminal_pane.rs:57` literal radius now uses
  `appearance::RADIUS_SMALL`.

Not verified: no native GUI fixture, `cargo xtask integration` or manual run.
Not tested: `ctl wait` timeout against a live daemon, text reaching a real
agent PTY (Ask agent, Resume, New task), the init command in a real shell,
mouse drag in the session tree, and the `open_link` failure path.

## Pane zoom and floating dock-back (2026-11-07)

- Zoom pane (`zoom_pane`, Cmd+Shift+Enter; Ctrl+Shift+Enter on Linux, the
  caption ⤢ button, the editor tab-bar button, the pane menu) shows one
  main-dock terminal or native editor in a center card over the dimmed
  workspace. Main-dock pane bodies paint in a view-keyed `scope_id`, so the
  overlay paints the same widgets; the dock pane paints a placeholder while
  zoomed.
- Headless tests (`app::tests::pane_zoom`): one body a frame for a terminal
  and an editor (both fail with the dock placeholder removed; the editor case
  also trips egui's layer-change debug assert); a click in the card keeps
  the zoom and a margin click restores it with focus; Esc stays with the
  pane; Settings, an ended session or another tab ends the zoom; header
  request and second click; floating "Dock back to main window" returns one
  pane to its home tab and keeps the window for the rest; "Dock back all"
  and the last pane close the window.
- `cargo clippy -p terminator --all-targets [--features
  terminator/test-support] -- -D warnings`, `cargo test -p terminator
  -p terminator-core --locked` (GUI 1394 passed, 5 ignored; 1527 with
  test-support) and `sh scripts/check.sh sarah` passed. `cargo fmt` could
  not run in the agent worktree; `rustfmt --edition 2024` ran on the changed
  files.

Not verified: no native GUI fixture or manual run. Not tested: the real PTY
resize when the zoom opens and closes, the floating corner button in a real
second OS window, and a WKWebView pane under the zoom backdrop.

## Markdown preview compared with MarkEdit (2026-11-10)

Compared with MarkEdit's (GitHub-style) preview on four real documents (a
README, a long report, a plain-line checklist and a table-heavy status file).

- Block gaps: each block slice started with the boundary blank line, which the
  viewer turned into an extra break, and the host added two `"\n"` labels (two
  rows each in a vertical layout). A one-blank-line gap was 163 px against a
  19 px row. Now 21.6 px between blocks and 29.4 px before a heading; a
  heading at the start of a viewer call adds no empty row.
- Tables: laid out row by row instead of `egui::Grid` (wrapped cells
  overlapped the next row), with CSS-like column widths, a column gap, bold
  headers and a horizontal scroll area only for tables that cannot fit. Each
  block has its own ID scope (blocks' tables shared one Grid ID and widths).
- `**bold**` uses the bold face; a paragraph after a nested list starts its
  own row at the item's text indent.
- New tests: `one_blank_line_between_blocks_adds_no_extra_break`,
  `a_paragraph_after_a_nested_list_starts_its_own_row_at_the_item_text`,
  `long_table_cells_wrap_inside_the_column_and_rows_never_overlap`,
  `bold_text_and_table_headers_use_the_bold_face`.
- `cargo clippy --workspace --all-targets --all-features -- -D warnings`,
  `cargo test -p terminator --locked` (1564 passed, 5 ignored) and
  `sh scripts/check.sh sarah` passed. A temporary headless dump of every
  painted row of the four documents showed no clipped or overlapping rows
  except the 5-column step table, whose longest words exceed the column; it
  scrolls, as in MarkEdit. A debug package (`cargo xtask package --debug`)
  against an isolated daemon was compared with MarkEdit by screenshot.

Not verified on screen: pages below the first screen (the isolated app could
not take focus to scroll); they were checked only in the headless dump.
Remaining differences: line height (19 px rows against MarkEdit's 24 px),
loose lists keep tight item spacing, and extra source blank lines stay
visible (MarkEdit collapses them).

## ctl wait --changed, Perforce jobs, Local History limits, agent hooks, ntfy server (2026-11-12)

- `ctl wait --changed`: unit tests `ctl_wait_changed_ignores_the_previous_turn_state`,
  `ctl_wait_changed_accepts_a_first_agent_record`. No live daemon run.
- Perforce long actions: `a_second_long_perforce_action_is_refused_while_one_runs`,
  `a_second_long_perforce_action_waits_for_the_first_reply`,
  `a_cancelled_perforce_action_is_a_note_not_an_error`,
  `a_running_perforce_action_shows_progress_and_cancel_stops_it`,
  `a_long_action_reports_only_its_last_lines`. The Ctrl-C then kill path is
  `run_cancellable` (already covered by the commit job tests). No Perforce
  server was used; `scripts/test-perforce.sh` was not run.
- Local History: `prune_keeps_only_the_newest_entries_of_each_file`,
  `prune_drops_the_oldest_entries_of_all_files_until_under_the_size_budget`,
  `list_page_returns_the_timeline_in_pages_with_the_total`,
  `local_history_page_reply_fits_one_frame_for_a_large_timeline`,
  `local_history_limits_default_for_old_settings_and_are_bounded`.
- Agent hooks: isolated-home installer tests in
  `crates/integrations/src/agents_tests.rs`. Hook formats come from the
  official documentation only; no Gemini, Copilot, Droid or Qwen CLI was run.
- ntfy: `ntfy_notice_text_and_click_are_opt_in`,
  `ntfy_uses_the_configured_server`,
  `the_worker_reads_the_token_once_and_uses_a_new_one_at_once` (in-memory
  credential store), `ntfy_posts_json_to_http_server` (local HTTP server,
  checks the `Authorization` header that curl reads from stdin),
  `a_token_that_could_break_the_curl_config_is_refused`. The OS keychain was
  not touched by tests; a real ntfy server was not used.

## Agent review loop and task worktrees (2026-11-12)

- Diff toolbar: each counter sits between its arrows; the whole-file
  control is a labeled Stage file (Plus) / Unstage file (Minus); gutter
  Unstage is Minus; Undo is Undo2 with its history menu; Refresh is in the
  view menu. Hunk tips show `s`, `u` or `x` only on the selected change.
  Tests: `gutter_glyphs_have_one_verb_each_and_unstage_is_not_an_arrow`,
  `hunk_tips_show_the_diff_key_only_on_the_selected_change`,
  `counters_shorten_on_a_narrow_toolbar`.
- Review notes: Add note (selected change, picked lines, or a right-clicked
  line) and Send, which opens Ask agent with all notes of the repository
  as one line of `@path#L` references. Notes are GUI memory only (lost when
  the GUI exits). Paste never writes Enter; only Paste and send does.
  Tests: `a_note_on_the_selected_change_joins_the_repository_batch`,
  `review_notes_follow_the_prompt_on_one_line_without_enter`,
  `a_multi_line_note_becomes_one_line_so_no_enter_is_pasted`,
  `add_to_agent_context_pastes_no_enter`.
- Task base: New task saves the start commit in `ui-preferences.json`
  (`task_bases`); older worktrees use the merge base with the main
  checkout's branch. Worktree rows count `+added −deleted` from it, and
  Changes since task start lists base-to-working-tree files (read-only Git
  jobs, real `git` in temporary repositories:
  `changes_since_task_start_include_committed_uncommitted_and_new_files`).
- `.worktreeinclude`: listed ignored files are copied into a new task
  worktree by a GUI job; links are not followed and existing files are
  kept (`listed_ignored_files_are_copied_and_nothing_else`,
  `an_existing_file_is_kept_and_links_are_not_followed`). The setup command
  is typed as `setup && agent` without Enter.
- New task form: Task name (focused), Agent, a summary line and Advanced;
  Create task is the primary footer button and waits for a task name.

Not verified on screen: the native app was not launched; checks are unit
and headless egui fixture tests.

## SSH onboarding, in-app sign-in, Explorer follows terminal (2026-11-18)

- Live sshd (`cargo xtask ssh --require`, Docker fixture, OpenSSH client on
  macOS): steps a–f unchanged; (b) the probe now reports host tools and a
  login shell. New (g): the password-only account `pw` failed a batch probe
  with `AuthFailed`; `SshSignIn` started one OpenSSH client with
  `SSH_ASKPASS=terminator-hook`; `SshSignInStatus` returned OpenSSH's prompt
  `pw@127.0.0.1's password: `; `AnswerSshPrompt` sent the answer; the sign-in
  replied `Ok`, and a batch probe then resolved `/workspace/project` through
  the new master.
- Unit: OSC 7 is taken out of the PTY stream and kept, split at every byte;
  other OSC numbers starting with 7 and oversized payloads pass through
  (`osc7_folder_reports_are_kept_and_removed_from_the_stream`,
  `other_osc_numbers_starting_with_7_and_oversized_reports_pass_through`).
  Explorer follows only on a changed report, never another host or a folder
  outside the root, and not while pinned (`follow::tests`).
- Unit: secrets are redacted in debug output; the sign-in client has no
  `BatchMode` but keeps strict host keys and the shared master; a waiting
  prompt takes one answer and a missing answer cancels at the deadline.
- Headless egui: Add SSH hosts plans one run per typed host and ticked alias,
  trusts an unknown key in the checklist (no modal), shows a prompt and sends
  the answer once, fails a password host with its reason without
  `ssh-askpass-v1`, probes a changed folder before adding, and draws the host
  field and config cards (`remote::onboard::tests`).
- `cargo test --workspace --all-features --locked`, clippy `-D warnings`,
  `cargo fmt --check` and `sh scripts/check.sh sarah` pass.

Not verified on screen: the native app was not launched, and OSC 7 was not
checked with a real remote zsh/bash in a live GUI terminal.

## iPhone settings, recent features, dictation package, iOS CI (2026-12-16)

macOS, no Xcode (Command Line Tools only). New native case
`cargo xtask gui feature-review` (isolated daemon and data, config and HOME;
Glow capture of the GUI): one paired fixture iPhone (`relay-devices.json`,
relay off), a hook-reported Claude Code agent with a fixture conversation in
the fixture HOME, a local fixture plugin, a generated PDF, an HTML page and
an SSH host on a closed port.

| Check | Result |
|---|---|
| Settings → Notifications → iPhone app: relay switch, Relay URL, notice text, Pair (off until Apply), paired device with Revoke | Works |
| Terminal access switch, per-device scope picker (View), Activity | Was hidden: the daemon did not advertise `remote-terminal-v1`. Fixed; now shown |
| Settings search "iphone", "phone page", "terminal access", "relay", "scope" | Was "No settings match". Fixed (section and row keywords) |
| Activity after a daemon restart | Was empty until a new event. Fixed: loads the newest lines of `relay-audit.log` |
| "iPhone attached (N)" header chip and PHONE pane chip | Needs a paired phone stream; covered by a headless egui test |
| Settings → Phone page | Works |
| Settings → Plugins | Fixture plugin listed as Off with Enable… and Remove… |
| Settings → Dictation | Works; this test build has no engine and says so |
| Prompt composer mic | Not on screen: the composer needs a verified live agent process; composer and dictation unit tests pass |
| PDF viewer | Works: page 1 of 1 rendered |
| Browser Pick element | Button toggles to selected; the WKWebView page is not in the egui capture, so the in-page pick was not checked |
| Transcript | Works: found by the hook's session id; user, agent, tool rows |
| New task Where row | Works: Local and the SSH host; an unreachable host shows its error and the tmux offer |
| Devices tool window, no devices | Works, but xcrun without Xcode showed a raw `simctl` error and "Ios:". Fixed: "iOS: simctl not found. Install Xcode…" |
| `cargo xtask package --debug` (dictation on) | Built `Terminator.app`; the bundled model SHA-256 equals the pin. A damaged cached model was downloaded again and checked |
| `.github/workflows/ios.yml` | `actionlint` passes. `cargo xtask ios-core --debug` made the Swift bindings here and stopped at the Xcode check, as designed; the xcframework, simulator build and Swift tests run only on the macOS runner |

Regressions: `daemon_advertises_iphone_terminal_access`,
`phone_and_iphone_searches_find_their_rows` (and
`every_painted_row_is_found_by_its_section_search` now paints the phone
rows), `activity_survives_a_daemon_restart`,
`missing_simctl_shows_an_install_xcode_hint`,
`iphone_streams_show_the_header_chip_and_the_phone_pane_chip`.

Not verified: a real iPhone, the relay, Face ID, push, a live phone stream on
screen, audio capture, and the iOS app build (no Xcode on this computer).

## Connor hooks and detection (2026-12-30)

Local checkout, `connor 0.1.5` installed. Added `connor` as a built-in agent:
process detection (`connor` executable), the local capital-C `AgentConnor` glyph
for the sidebar, terminal cards, launchers and inbox, and a hook installer for
`~/.connor/settings.jsonc` (JSONC-preserving edit of the `hooks` array, one
entry per Connor hook event, argv command with an ignored trailing marker).
Events normalize from Connor's `event`/`threadId`/`tool.name`/`tool.input`,
`reason` and `lastMessage` payload fields; `permission_request` for `ask_user`
stays waiting for input and opens no phone Allow/Deny prompt.

| Check | Result |
|---|---|
| `cargo test -p terminator-integrations` | 54 pass, including JSONC comment/user-hook retention, empty-file creation, round-trip install/remove and Connor lifecycle mapping |
| `cargo test -p terminator-core` | 538 pass, including the 12-agent catalog and `connor` detection |
| `cargo test -p terminator-hook` | 134 pass |
| `cargo test -p terminator --lib icons` | Agent icon table check passes |
| `cargo test -p terminator --lib agent_launch` | 9 pass; the agent list grows its popup height with the catalog so `Custom command` stays reachable |

Not verified: a live Connor chat/tui session on screen, Connor's own hook
execution of the installed command, and the sidebar card with a real Connor run.

## Guards for repeated breakages

Ordinary tests, so `cargo nextest --workspace` and `check.sh test` run them
everywhere:

- `crates/xtask/src/guards.rs`: `workspace_version_is_the_same_in_lockfile_and_ios_project`
  (Cargo.toml, Cargo.lock, ios/project.yml), `rust_toolchain_pins_agree`
  (rust-toolchain.toml, workflows, Dockerfiles vs workspace `rust-version`),
  `advisory_ignores_agree_in_every_scanner_config` (.cargo/audit.toml,
  deny.toml, osv-scanner.toml).
- `crates/daemon/src/startup.rs`: `every_capability_constant_is_offered_to_clients`
  (each capability constant is advertised by the daemon or the phone list).
- `sh scripts/check.sh windows-check` passes `--all-targets`, so a Unix-only
  test helper without `#[cfg(unix)]` fails the Windows cross-check before
  Windows CI.

Verified on macOS arm64: both xtask guards fail when a version or toolchain pin
is edited out of line (restored after); `cargo test -p xtask guards`,
`cargo test -p terminator-daemon startup::tests`, `sh scripts/check.sh fmt`,
`sarah`, `sh scripts/check.sh windows-check` and `cargo clippy --workspace
--all-targets --all-features --locked -- -D warnings` pass.
