# Agent integration contract

## Built-in targets

| Agent | Installer destination | Observed/mapped events | Validation boundary |
| --- | --- | --- | --- |
| Claude Code | `~/.claude/settings.json` | Start, prompt/tool progress, input/permission notification, permission request, subagent start/stop, completion, failure, end | Installed CLI 2.1.260 identified; official hook schema and isolated installer/normalizer tests. No paid model run was made. A subagent (`agent_id`) is a child record; a root Stop stays quiet while a child that reported in the last 10 minutes still works. A child ends on its SubagentStop and a later tool event does not reopen it (only SubagentStart does). On a root Stop, children silent for 10 minutes are marked completed, so a lost SubagentStop (or an install from before these hooks) cannot hold the root on Working or silence its notice; a root SessionEnd ends all children. Reinstall hooks to add SubagentStart/SubagentStop. |
| Codex | `~/.codex/config.toml` under `hooks` | Start, prompt/tool progress, permission, input tool request, completion, interrupt/end | CLI 0.153.4 identified; its `hooks` feature is enabled. Configuration matches the upstream schema. Failure/input coverage depends on the events exposed by that CLI. |
| OpenCode | `~/.config/opencode/plugins/terminator.js` | Session status/idle/error/end, execution started/succeeded/failed/interrupted, permission and question (v1/v2), form created/replied/cancelled | CLI 1.18.31 identified; dual-entry plugin (`server()` for 1.18.29+, `setup()` subscribe for V2). Generated sequence and invocation IDs avoid conflating repeated deliveries. Form payloads use nested `data.form`/`properties.form` session and id fields. Live provider combinations were not exercised. Existing installs update automatically when the app starts, or with Settings → Agent hooks → Repair. |
| Muse Code | `~/.config/muse/settings.json` (user hooks). Install also writes `~/.muse/hooks.json` for older CLIs and trusted project hooks. | Start, prompt/tool progress, permission, subagent start/stop, completion/end | CLI 1.4 reads user hooks from `settings.json`. Tool and subagent events use a different session id than Stop; the sidebar follows the conversation id so a later tool event does not stay Working. CLI 1.0.3-R2198.1 was tested with the offline echo provider. Its cleared hook environment is handled by ancestor correlation. |
| Grok Build | `~/.grok/hooks/terminator.json` | Start, prompt/tool progress, input/permission notification, completion/failure/end | CLI 1.0.13 identified; official Grok hook format. Imported Claude hook commands are ignored when the actual agent is Grok, avoiding duplicate agent attribution. |
| Cursor | `~/.cursor/hooks.json` | Session start, prompt submit, tool progress, assistant response, stop (completed / error / aborted), session end | User hooks, schema version 1. The command prints `{}` (or `{"continue":true}` for `beforeSubmitPrompt`) so Cursor does not treat an empty body as a block. Permission hooks are not installed: `preToolUse`, `beforeShellExecution`, `beforeMCPExecution`, `beforeReadFile`, and `subagentStart` block the action when the body does not match their schema. Cursor has no observer for a native approval or question dialog, so those states are not reported. Presence matches `cursor-agent` and the Node entrypoint under `cursor-agent/versions/<version>/index.js`. This supports the `agent` launcher without matching Grok's unrelated `agent` command or arbitrary `index.js` scripts. Hook ancestry uses the same command-line matcher. CLI 2026.10.19-6bbf2c4 in ask/print mode emitted only sessionStart/sessionEnd in a real Reply OK check. The sessionEnd reason maps completed to Completed and error to Failed; aborted stays Unknown, and window/user close stays Stopped. A preceding matching stop does not create a second notice. Completion appears in the inbox by default; select Completed under OS notifications for a desktop banner. |
| Gemini CLI | `~/.gemini/settings.json` under `hooks` | Session start, prompt (`BeforeAgent`), tool progress (`AfterTool`), tool permission notification, turn end (`AfterAgent`), session end | Official hook reference (events, `session_id`, `hook_event_name`, `notification_type: ToolPermission`, timeout in milliseconds). Gemini parses hook stdout as JSON, so the command prints `{}`. No installed CLI was run. |
| GitHub Copilot CLI | `~/.copilot/hooks/terminator.json` (version 1) | Session start, prompt submit, tool progress, stop, permission/question notification | Official hooks configuration reference. PascalCase event names select the VS Code-compatible payload with `session_id` and `hook_event_name`. The lowercase `notification` hook is asynchronous and carries `hook_event_name: "Notification"`, `sessionId` and `notification_type`; its `permission_prompt` and `elicitation_dialog` types map to waiting states. `permissionRequest` runs before automatic permission decisions and stays uninstalled. `COPILOT_HOME` is not followed. No installed CLI was run. |
| Factory Droid | `~/.factory/settings.json` under `hooks` | Start, prompt/tool progress, input/permission notification, completion, end | Official hooks reference: Claude-compatible events and payload, timeout in seconds. No installed CLI was run. |
| Qwen Code | `~/.qwen/settings.json` under `hooks` | Start, prompt/tool progress, input/permission notification, permission request, completion, failure, end | Official hooks documentation: Claude-compatible events and `notification_type` values, timeout in seconds. No installed CLI was run. |
| Connor | `~/.connor/settings.jsonc` under `hooks` (array of `{event, command}`) | Session start, prompt submit, pre/post tool, turn end, permission request, notification (question/permission/turn gate), session end, pre-compact | Connor 0.1.5 documented hook protocol: the `command` argv runs without a shell from the repo root with the event JSON on stdin, and the helper never answers, so Connor's own permission prompts stay with the user. Settings are JSONC, so edits keep comments and unrelated keys. The marker rides as an extra ignored argv word since there is no shell for a comment. `threadId` is the provider session (`connor chat --resume <id>`). Detection matches the `connor` executable and shows a local capital-C glyph (`agent-connor.svg`). No live Connor chat session was exercised. |

Not added: Kiro CLI (`~/.kiro/hooks/*.json`) does not document its stdin
fields, and Amp's hook or plugin API was not found in official documentation.
Use `terminator-hook emit` for them. Gemini CLI, Copilot CLI, Factory Droid and
Qwen Code have presence (process) detection by executable name (`gemini`,
`copilot`, `droid`, `qwen`; the Node CLIs also as `node <bin>/gemini`,
`…/copilot`, `…/qwen`), use the generic agent icon (no brand glyph is bundled),
and leave a resume command from the hook `session_id`: `gemini --resume <id>`,
`copilot --resume=<id>`, `droid --resume <id>`, `qwen --resume <id>`, as each
CLI documents. Being in the catalog also lets Settings → Agent hooks find their
CLIs on PATH before it installs hooks, and lists them in New agent session. No
installed CLI of these four was run to confirm the process names or that the
hook `session_id` is the ID `--resume` takes.

Connor's hooks are listed per event: one entry per event names
`terminator-hook event connor --data-dir … --runtime-dir … terminator-managed:v1`.
The helper ignores the trailing marker word. Its `ask_user` tool fires a
`permission_request` with the `ask_user` tool name and a `notification` with
`reason: "question"`; both map to waiting for input, open no phone Allow/Deny
prompt, and a notification `reason` of `permission` or `turn_gate` maps to
waiting for permission. Hook payloads can include a tool call's input or result,
so the helper accepts up to 2 MiB of stdin.

Transcript: the GUI reads the conversation file of Claude Code
(`~/.claude/projects/<folder>/<id>.jsonl`: `user`, `assistant`, `system`
records; `text`, `thinking`, `tool_use`, `tool_result` blocks; meta and
sidechain records skipped), Codex (`rollout-…-<id>.jsonl`: `response_item`
`message`, `reasoning`, `function_call`, `custom_tool_call`, `local_shell_call`,
their outputs, and `apply_patch` as diffs; `event_msg` repeats are skipped),
Connor (`~/.connor/repos/<repo>/threads/<id>.jsonl`: `message` records with the
same Anthropic blocks as Claude Code; `notice` of a pruned conversation),
Grok (`~/.grok/sessions/<folder>/<id>/chat_history.jsonl`: `user`, `assistant`
with `tool_calls`, `reasoning` summary and `tool_result` records) and Cursor
(`~/.cursor/chats/<folder>/<id>/store.db`: SQLite content-addressed blobs; the
`meta` row `0` is hex JSON naming the root blob, whose protobuf field 1 lists
the message blobs in order). Cursor and Grok prompts inside `<user_query>` are
shown without their injected context. `<id>` is only the hook's
`provider_session_id`, a plain id of ASCII letters, digits, `-` and `_`.
Unknown or malformed records are ignored. The file is read only, never a
lifecycle, presence or input source.

Agent usage (`agent-usage-v1`): the normalizer keeps `model` and
`permission_mode` from the hook input when the agent sends them (Claude Code:
`model` on SessionStart and `permission_mode`; Codex: `model` and
`permission_mode`; Factory Droid: `permission_mode`). Gemini CLI puts the model
only in `BeforeModel`/`AfterModel` `llm_request`, which is not installed, and
Copilot CLI documents neither field. No agent's hook input documents context
fullness or cost.

Claude Code sends `model` in hook input only at SessionStart, so a `/model`
change does not reach the hooks. When the opt-in Claude Code status-line
source is installed, `terminator-hook statusline` also reads `model.id` (else
`model.display_name`) from the status-line input. Inside an app-created
terminal (`TERMINATOR_SESSION_ID` set, same ancestry check as hooks) it sends
`Request::HookUsage` (`agent-usage-statusline-v1`): a normalized usage-only
event for the same agent run. The daemon merges only its `usage` into an
agent it already knows (the newer value wins). It never creates an agent and
never changes lifecycle, notices, presence or notifications. The helper sends
only when the model differs from the last one sent for that terminal and
session (`claude-statusline-models.json` in the data folder), retries a
failed send after 30 s, and sends in the background while the user's own
status-line command runs; that command's output passes through unchanged.
Failures are silent. Older daemons reject the unknown request, so nothing
changes there. Without the status-line source, only hook input is used.

Permission prompts (`permission-reply-v1`, used by the iPhone app, see
`docs/PHONE_RELAY.md`): the normalizer adds a `prompt` signal to hook events,
made in the hook helper from the agent's own hook input. `PermissionRequest`
opens a prompt with the tool name, a one-line summary of the tool input
(command, file path, URL…, at most 160 characters), whether that line shows
every field that changes what the call does (`complete`; without it the phone
gets Deny but no Allow) and a key (SHA-256 of tool name and input). A
short edit or MCP input can be in the summary in full. The signal also has every
field of the call in full (`details`, at most 8 KiB; none when it is longer, has
a hidden character or an unknown field). The daemon keeps `details` only in the
memory of the open prompt, for `permission-details-v1`; they are never in the
spool, SQLite, a push or a log. Each open prompt is
tracked by its own key: `PostToolUse` and `PostToolUseFailure` close only the
matching notice and phone request; other tool activity never resolves another
request. `Stop`, `StopFailure`, `UserPromptSubmit`, `Interrupt` and `SessionEnd`
close all. Claude Code's `Notification` with `permission_prompt` comes about
6 s after the prompt: with a matching open request it is only a reminder and
never reopens a closed turn. Without a matching request it can raise a passive
inbox alert for notification-only providers (such as sandbox network prompts);
it never opens a phone answer. Exact duplicate deliveries with the same request
ID and body change nothing; conflicting bodies under one ID keep the phone
answer withheld. Claude `idle_prompt` is an idle reminder that keeps the
Completed state, never Waiting input; `elicitation_dialog` stays Waiting input.
Subagent events carry their own child invocation and never drive the parent
session's lifecycle. Claude Code now also installs `PostToolUseFailure`
(Repair adds it). Codex `Interrupt` resolves the run's open notices. The hook
still prints no permission decision.

Delivery: a `PermissionRequest` hook sends its event and waits for the
daemon's reply at most 250 ms, so the agent shows its prompt almost at once
(the daemon's answer is not used; on macOS a socket closed before the daemon
accepted it could lose the event). When no daemon
answers, the helper appends the event to `$data/hook-spool/events.jsonl`
(folder 0700, file 0600, file lock, at most 256 events and 1 MiB, oldest
dropped, events over 1 hour dropped). The daemon takes spooled events at start
and before each new hook event, in order, with the terminal's token checked as
for a live hook. An event for a session it does not own stays. Replay compares
each queued event with the state accepted before replay, keeps queued events
of one run in order even in the same second, and applies all changes before
publishing alerts or phone actions. An event older than the agent's last update
changes nothing; a spooled event older than 60 s or with uncertain order
updates lifecycle but never offers a phone Allow.

These are capability targets, not an assertion that all providers report identical lifecycle events. A missing callback cannot reliably be replaced with “the terminal was silent.” In particular, failures and clarification prompts are only reported when the integration receives an appropriate event. CLI upgrades may change their configuration or payloads.

Installers add/remove only managed command entries (or the app's own OpenCode plugin), retain unrelated configuration, and create a backup before mutation. No credentials or account setup are modified. Installation does not launch a provider.

Detection coverage is separate from installers: Pi has process-identity
detection but no hook installer, and lifecycle reporting still requires
hooks for every agent, including Pi. The GUI shows detected processes
without hook state as Status unavailable, never Working or Idle.

## Manual integration

Within an app-owned terminal, send a JSON event to `terminator-hook emit` on stdin. The session ID is taken from the terminal environment rather than trusted from the payload. Required example:

```json
{
  "protocol_version": 1,
  "event_id": "unique-delivery-id",
  "terminal_session_id": "overridden-by-helper",
  "agent_invocation_id": "unique-agent-run-id",
  "agent_kind": "my-agent",
  "provider_session_id": "provider-conversation-id",
  "state": "waiting_input",
  "request_id": "unique-question-id",
  "sequence": 12,
  "summary": "Choose the migration strategy",
  "details": "A short explanation intended for the local user",
  "resume": null
}
```

States: `unknown`, `running`, `waiting_input`, `waiting_permission`, `completed`, `failed`, `stopped`. Use a new invocation ID for a new process/run; provider conversation IDs may be reused when resuming. Use request IDs to distinguish separate questions and stable event IDs for retries. Include a monotonic sequence if your source guarantees it.

The helper exits successfully without emitting a permission decision even if delivery fails. Input is size/time bounded. Events are accepted only for live app sessions, with authenticated local IPC. Hooks outside an app-owned ancestry are inert. If an agent strips environment variables, pass `--data-dir PATH --runtime-dir PATH` after `emit`/`event`, as the built-in installers do. These are paths, not authentication tokens. The helper still verifies live process ancestry before correlating the event.

If an agent executes hooks in a shared process that has neither the terminal environment nor a matching ancestor shell, use that agent's supported mechanism to propagate the session capability explicitly. The application must not guess the association.

The app displays provider resume commands for manual copying; it never executes them. Built-in templates are `claude --resume ID`, `codex resume ID`, `opencode --session ID`, `muse resume ID`, `grok --resume ID`, and `cursor-agent --resume ID`. A custom event can omit resume information. Do not put credentials in summaries, details, or resume arguments.

## References

- [Claude Code hooks](https://code.claude.com/docs/en/hooks)
- [Codex hook engine](https://github.com/openai/codex/tree/main/codex-rs/hooks) and [config schema](https://github.com/openai/codex/blob/main/codex-rs/core/config.schema.json)
- [OpenCode plugins](https://opencode.ai/docs/plugins/) and [V2 plugin migration](https://opencode.ai/v2/docs/build/plugins/migrate-v1)
- [Muse Code SDK](https://github.com/meta-models/muse-code-sdk); installed CLI echo-provider testing verifies the project hook path and payloads.
- [Grok hook guide](https://github.com/xai-org/grok-build/blob/main/crates/codegen/xai-grok-pager/docs/user-guide/10-hooks.md)
- [Cursor hooks](https://cursor.com/docs/agent/hooks)
- [Gemini CLI hooks](https://geminicli.com/docs/hooks/reference/)
- [GitHub Copilot hooks configuration](https://docs.github.com/en/copilot/reference/hooks-configuration)
- [Factory Droid hooks](https://docs.factory.com/reference/hooks-reference)
- [Qwen Code hooks](https://qwenlm.github.io/qwen-code-docs/en/users/features/hooks/)

## Idle-shell close (2026-09-15)

Closing a shell tab asks only when something besides the launched shell is
running: a child process, a non-shell foreground process group, or a live agent.
An idle shell, a waiting builtin without children, and half-typed input close
without confirmation. Generated startup files still install cwd hooks; they do
not gate close on prompt acknowledgments. Older shells may still emit `prompt`
helper calls; the daemon ignores them. The GUI never infers readiness from
terminal text.

## ntfy phone notifications

Settings → Notifications includes an opt-in ntfy toggle, channel (topic on
`ntfy.sh`), and optional machine name. Subscribe to that channel in ntfy. The
machine prefixes titles, for example `[laptop] codex: Needs permission`.
Only agent name and status are sent; hook summaries, details, paths and prompts
are excluded. To remove it, clear the channel (the toggle switches off) or
turn the toggle off; Apply stays available either way. Delivery uses ntfy's
[JSON publishing API](https://docs.ntfy.sh/publish/#publish-as-json).

The daemon queues pings after accepting and deduplicating a hook notification.
The selected **In app** events control which states send; desktop focus and OS
notification selections do not suppress ntfy. It continues with the GUI closed.
No hook reinstall is required. `ntfy-v1` gates the settings UI; sessions owned by
older daemons do not gain this delivery until they use a supporting daemon.
Settings are stored with functional settings in SQLite.

Delivery uses `curl` (required on PATH), one worker and a 64-item bounded queue.
Requests time out after eight seconds and are not retried; queue overflow drops
pings rather than blocking hooks. Failures log a generic daemon message and do
not affect lifecycle tracking. `TERMINATOR_NO_NOTIFICATIONS` suppresses delivery
for fixtures.

With `ntfy-server-v1`, Settings → Notifications also has:

- **Server**: a self-hosted ntfy URL (http or https). Empty uses ntfy.sh.
- **Click opens**: an optional URL that the push opens when tapped (ntfy
  `click`).
- **Include the notice text**: off by default. When on, the hook summary
  (for example the agent's question, at most 500 characters) follows the
  status line. Details, paths and tool input are never sent.
- **Access token**: Save token sends it to the daemon with `NtfyToken`. The
  daemon's ntfy worker thread writes it to the OS credential store (service
  `dev.terminator.ntfy:<data dir>`), never the IPC handler, and reads it
  there once before the first push. Remove token deletes it. The token is
  never in settings, logs, the process list or a temporary file: curl reads
  the request, with the `Authorization: Bearer` header, from stdin
  (`--config -`).

Send test posts to the draft server without a token. To check a protected
server, Apply and use Send hello from all agents, which goes through the
daemon. Telegram and keep-awake are not supported.

Pushes are time-gated while the inbox keeps every notification: repeats
from one agent run and state are held back for 60s, and any push holds
back every other push for 60s, so a burst buzzes once. Permission and explicit
question pushes use a separate urgent budget, so a completion push never hides
them; urgent bursts are combined into one count and the open requests are
rechecked just before sending. A state change from the same run (waiting, then
completed) is its own budget. The Agents inbox likewise folds one session's
pending notices into a single row; row actions apply to the whole group.

## Phone page (approve and reply from a phone)

With `remote-reply-v1`, Settings → Notifications → Phone page serves one small
page from the daemon (axum) on `127.0.0.1:PORT` only (default 8787). It is off
by default. Terminator has no TLS and never binds a LAN address: reach the page
through your own tunnel (Tailscale Serve, `ssh -L 8787:127.0.0.1:8787 host`,
Cloudflare Tunnel). Add the name the tunnel sends as Host (for example
`laptop.tailnet.ts.net`) under Tunnel host names; any other Host header gets
421. The daemon worker starts and stops the listener within a second of Apply,
without touching sessions; a busy port shows its error and is tried again
every 5 seconds (an older daemon generation may still hold it).

Pairing: New pairing code (or `terminator-hook remote pair`) shows an
8-character code as text and QR. It works once, for 5 minutes. The phone types
it on the page and gets a 256-bit device token; the daemon keeps only its
SHA-256 in `$data/remote-reply-devices.json` (mode 0600) and compares hashes in
constant time (`subtle`). Five wrong codes in 5 minutes burn the code and lock
pairing for 5 minutes; 20 unknown tokens in a minute lock the API for a
minute. The page keeps the token in `localStorage` and sends it only as
`Authorization: Bearer`; no cookies. Codes and tokens are redacted types and
never appear in argv, URLs, logs or debug output. Paired devices and Revoke
are in Settings and `terminator-hook remote devices|revoke ID`.

The API is an allowlist, not a proxy of daemon requests: list agent notices,
Peek (read-only screen snapshot, `screen-v1`) of a listed notice, Reply,
Dismiss and Snooze 15 min. A reply is one line, at most 2 KiB, with control
characters (line breaks and Escape included) removed, and is typed into the
agent's terminal without Enter. It is bound to the notice id and the state the
phone showed: a dismissed or resolved notice, another state, or an agent that
no longer waits for input or permission answers 409 and types nothing. There is
no attach, spawn, worktree, shutdown or Enter. By default the page shows the
agent name, state, project and terminal name; the notice text (it can hold the
agent's question) shows only with Show the notice text. Every answer has
`Content-Security-Policy: default-src 'none'; script-src 'self'; style-src
'self'; connect-src 'self'` and agent text is set with `textContent` only.

## Notification self-tests

Settings → Notifications → Send test posts directly to ntfy.sh with the draft
channel; it needs no Apply and no live terminal. If the test arrives but real
alerts do not, check the toggle, Apply, and the selected In app events. Copy
test command gives the equivalent `curl` for any terminal.

In Settings → Agent hooks, select **Test notification** beside an agent to
send one sample event. This tests notification delivery without running the
agent or its hooks. **Repair** reinstalls the hooks and checks for the
Terminator marker in the configuration. The result appears above the list.
Installed hooks are also checked and updated to the current build when the
app starts; unchanged files are left alone, and a changed file keeps a backup.

Settings → Agent hooks → Send hello from all agents emits one `waiting_input`
hello per built-in agent to the active (or first live) terminal through the
normal hook path, so it exercises the Agents inbox, desktop, and ntfy together.
It uses saved settings, needs Waiting input enabled, and works even for agents
whose hooks are not installed. Copy hello command gives a
`terminator-hook emit` loop to paste inside a Terminator terminal instead.
