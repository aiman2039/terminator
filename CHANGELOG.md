# Changelog

## Unreleased

- Transcript and Reader mode also read the conversation of Connor, Cursor and Grok terminals (from each CLI's own file, found by the id its hook reported), so they no longer show a "no transcript file" note. Before, only Claude Code and Codex were supported. Cursor's SQLite store is read whole again when it changes.
- **New chat** in the `+` menu opens its tab. Before, a click did nothing.
- macOS: **Install updates and relaunch automatically** installs without a prompt. Before, the package did not allow Sparkle to download in the background, so each update asked. The first update to this version still asks.
- Chat: **New chat** opens a conversation with an agent as messages in a tab, with markdown, tool calls, patches and permission cards, not as a terminal. The list at the top moves the same conversation between Claude Code, Codex and OpenCode. The daemon owns the chat, so a reply goes on when the window closes, and a tab opens its conversation again after a restart. Needs `connor` on PATH, a project on this computer, and a session service with `chat-v1`. See docs/CHAT.md.
- Linux release archive installs: Settings → Updates has **Install updates and relaunch automatically** (off by default). The release tarball's exact GitHub URL and SHA-256 (against `SHA256SUMS.txt`) are verified before it extracts on a worker; the app saves files and the workspace, atomically swaps the install folder, and reopens the new GUI while sessions stay in the daemon. Skipped versions, package-manager installs and archives whose parent folder is unwritable do not auto-install.
- iPhone app pairing: the QR scanner reports a code that is not a Terminator pairing link (for example the Phone page code) instead of ignoring it, and the Pair screen now points to Settings → Notifications → iPhone app → Pair iPhone. The default relay URL is `wss://terminator-relay.cyberdyne-systems.si`.
- iPhone app: notices, the permission screen and the session list name every agent Terminator detects (Connor, Cursor, Grok, OpenCode, Muse Code, Pi, Gemini CLI, Copilot CLI, Factory Droid, Qwen Code). Before, they showed the raw kind, such as `connor`.
- iPhone app: a chat message sent while the agent works is now sent. Before, it was only typed, and waited until you pressed Enter in Terminal. The same applies to an agent that just started, was interrupted or failed. Send never presses Enter at a permission prompt, also one of a subagent. Needs a computer with `remote-chat-submit-v1`.
- iPhone app: Chat shows more markdown tables as tables: with a `|` in code (also in the header), in a quote, and in your own messages, such as a pasted report. The columns share the width of the screen, so no column is hidden at the right; only a table with many columns scrolls sideways. A bold link no longer shows `**`.
- iPhone app: the screen that a notification opens fits the width of the iPhone. Pinch or use the text size menu to make it larger; the size is saved. Before, a wide terminal showed only its left part.
- Swarms and flows: background agents get the PATH of your own shell. Before, a swarm that you started from the app failed every task with `claude: command not found` when the agent was in a folder such as `~/.local/bin`. A start with a missing agent now stops with an error before any task runs.
- Agent swarm: Stop now ends all agents of the board. Before, a worker whose task was done kept its terminal and its agent process (about 1 GB each with OpenCode) after Stop. Stop and Remove also end agents whose runner is gone.
- Agent swarm: a failed card shows why it failed and has Retry, and the board has "Retry N failed". When failed tasks hold up the rest, the status line says so.
- Agent swarm: Start Swarm is always visible in the New swarm form, also in a small window; the fields above it scroll. The board, the task thread and long decisions also fit small windows.
- Projects sidebar: the task worktrees of a swarm are one row with the swarm's title and task states. A click opens the board, and a task row opens that task there. The worktree is in the row's menu.
- OpenCode has a Model list (`provider/model`). A model starts `opencode mini`, the OpenCode 2 screen that takes `--model`. Flows and swarms start OpenCode 2 with its own server, so its state goes to the correct terminal.
- Terminals: a middle click on Linux pastes the PRIMARY selection into the terminal from a background worker. Mouse-reporting apps keep the click, copy/hints modes block the paste, and broadcast input sends it to every shell of the tab (more than one line asks first).
- Terminal links: a click or Cmd+click (Ctrl+click on Linux) on a path or link opens its file menu also in apps that use the mouse, such as Neovim and agent TUIs, the same as in a shell. Ctrl+C stays with the app. `file.rs#L7-L12`, `file.rs:7-12`, `#L7C3` and Markdown links open at their line. A file menu that waits for a slow path does not open after you type or leave the window.
- Releases now have `.deb` (Debian 13+, Ubuntu 24.04+) and `.rpm` (Fedora 40+) packages for x86-64 and ARM64. The packages now require the correct glibc version and all the libraries that the app loads, so an install on a system that is too old stops with a clear error.
- Flows and swarms: choose the agent and its model from lists. A flow step shows Agent, Model and "Runs as: claude --model opus"; the New swarm form has them for the lead, the workers and the reviewer. Model has Default (the agent's own settings), the aliases that `claude --help` names, models that live agents reported, and a field for another name. Claude Code, Codex and Cursor have a Model list; other agents do not. Custom command keeps shell steps as they are. The choice stays in the command text, so flow files and swarm boards keep their format. `terminator-hook swarm start` has `--lead-model`, `--worker-model` and `--reviewer-model`. A race can give each racer its own model (`agents = ["claude --model opus", "codex"]`).
- Remote flow agents over OpenSSH: SSH Hosts → Set up remote agents has Connect with SSH beside Connect with Mosh, so a flow step can run on a host behind `ProxyJump` or `ProxyCommand` (for example the OpenSSH config that Teleport's `tsh config` prints; Teleport itself is not tested yet). The same code check, host key check and folder, commit and conversation checks apply. After a lost connection the host finishes the turn, the flow reads its result, and the prompt is never sent again. A failed connection shows the error of OpenSSH or its proxy, with a `tsh login` hint for Teleport. Start has a Model, and a step runs only on a remote agent with the same agent and model. Needs a session service with `remote-agent-ssh-v1`; older ones offer Mosh only.
- Agent Swarm on other computers: the New swarm form has a Where column and "Workers on each computer", with this computer and the verified remote agents of each saved SSH host (SSH, jump host or Mosh; Teleport is not tested yet). SSH Hosts → Set up remote agents has Connect another agent for more than one worker on a host (`remote-agent-pool-v1`). The board stays on this computer, each task is sent once, and a lost connection never sends it again: the runner reads the original turn, also after Stop and Resume. A result that cannot be read, or a task whose files are on another computer, waits in Blocked for you and then runs on this computer. The board shows the computer, folder, branch and commit; nothing is fetched, merged or pushed. CLI: `swarm start --remote JSON`.
- Prompt composer: a draft is kept for each session after Esc or close. When the agent ends, the window stays open with your draft and a Copy button.
- Agents inbox: a card that waits for input has Reply (button, R, menu). It opens the composer, and your present tab stays after the send.
- Agents badge, header and status bar show one count: waiting agents in amber, or unread sessions when no agent waits.
- Clear saved scrollback… is now the last pane menu row and asks before it clears. The key and Find Action ask too.
- Find Action, Search Everywhere, Go to File and File structure find results when you type capital letters.
- What's New does not open by itself after an update. The status bar shows "Updated to X · What's new" until you open or close it.
- iPhone app: a tap on a notification always opens its notice. It closes an open sheet or session first, waits for the unlock, and on a slow connection shows "Opening the notice… Waiting for" the computer, with Cancel.
- iPhone app: Reply shows only while the agent waits for input. Open chat is the main button of a notice whose session this iPhone may open, and is also on the permission screen. When Peek is refused because notice text is off, the app names the computer setting to turn on.
- iPhone app: a permission request too long for one line shows in full (up to 8 KiB) on the permission screen, with every field and its exact text. Allow once turns on when the end of the text was on the screen, and allows exactly that text. The text is never saved, copied or put in a notification. Needs a computer with `permission-details-v1`; older ones keep Deny only for such a request.
- iPhone app: Needs you lists every waiting agent, one row per session, and the tab badge and app icon badge show the same count.
- iPhone app: the chat draft and the reading place stay when you go to Terminal and back or close the session. The draft is in memory only; a successful send or Forget clears it.
- iPhone app: you can name each computer after pairing, or with Rename in Settings. The name stays on the iPhone and also shows on notifications.
- iPhone app and relay security: every multi-line paste asks first, the screen stays covered until Face ID after a return from the background, copied text stays on the iPhone and expires after 10 minutes, a link with a different address asks first, Allow is off for a request that is not shown in full, and the daemon and relay have stricter limits.
- Updates no longer install one release after another. An open "update available" window stopped every check for the rest of the launch, so Install could install an old release and then offer the next one. Checks now continue after the window closes, and while it is open Terminator reads the update feed every 5 minutes: when a newer release is out, the window closes and the newest release is offered.
- iPhone app: Chat shows markdown tables as tables, with column alignment. Long cells wrap, and a wide table scrolls sideways.
- iPhone app: when you start an agent in an open terminal, the Chat tab appears in a few seconds. Before, you had to close the session and open it again.
- iPhone app: an agent session shows Chat and Terminal; its Reader tab, which showed the same conversation as flat text, is gone. Chat's menu now has Find (matches in messages, tool cards and diff paths, newest first, with Previous and Next), Copy All Text and Text Size (the iPhone setting or a fixed size for the chat). A terminal session without a chat keeps Terminal and Reader, and Reader keeps its saved display settings.
- iPhone app: Projects has a sort menu (Computer order or Name A–Z, saved on the iPhone). Pinned projects stay first.
- iPhone app: Projects has a New project button (and empty-state action) that adds an existing folder on the computer by absolute path (`remote-project-add-v1`, Full control). The daemon canonicalizes the folder, checks it is a directory, and rejects missing, relative or non-folder paths with a message. Needs a computer with `remote-project-add-v1`.
- Settings → iPhone app now shows Terminal access, the per-iPhone scope and Activity (the session service did not announce `remote-terminal-v1`). Activity keeps its recent lines across a session service restart. Settings search finds "iphone", "phone page", "terminal access", "relay" and "scope".
- Devices tool window: without Xcode it says "iOS: simctl not found. Install Xcode…" in place of a raw `xcrun` error.
- iPhone app relay (Settings → Notifications → iPhone app, off by default): the daemon keeps one outbound encrypted WSS connection to your relay (`wss://` only). Pair iPhone shows a QR code for 10 minutes; when the app scans it, both sides show a 6-digit code and only Approve adds the iPhone. Paired iPhones list notices, peek, dismiss, snooze and type a one-line reply without Enter (a reply to a changed notice is refused). New notices send an end-to-end encrypted push; notice text only with its own opt-in. Revoke closes the device at once. Also `terminator-hook relay pair|devices|revoke ID|status`. The loopback phone page stays.
- PDF viewer: `.pdf` files open in a read-only PDF tab (no PTY) from Explorer, the palette and Open file. Pages render off the GUI thread with the pure-Rust `hayro` crate, only while visible, at the current zoom. The header row has Zoom out, Zoom in, Fit width, Reload, Open as text and Open externally, and shows the page number. Cmd+= / Cmd+- / Cmd+0 (Ctrl on Linux) and Page Up, Page Down, Home and End work while the PDF has focus. A file over 256 MiB, a corrupt file or a password-protected file shows a message and Open as text. PDF JavaScript, actions and links are never run. PDF tabs use layout version 17; older GUIs do not load (or overwrite) that layout.
- Browser tabs: **Pick element** (design mode). Click the toolbar button (or Find Action → Browser: Pick element), then click an element in the page. A bar shows its selector, with Copy and Paste to agent: a Markdown block with the outerHTML (values and password inputs removed, at most 16 KiB) and its computed styles, labelled as page content from the tab's URL. Paste to agent never presses Enter. Esc or Cancel stops picking.
- Transcript (pane menu of a Claude Code or Codex terminal): a read-only chat view of the conversation, from the CLI's own file found by the conversation id that the hook reported. Prompts, markdown answers, tool calls that open on a click, and Codex patches as diffs. It follows the file while it shows. Copy per message; Reply… opens the prompt composer. It never types into the terminal.
- Data-only plugins: a folder with `plugin.toml` adds themes, tasks, flows and launch layouts, shown as `plugin-id: name` in Settings → Appearance, Run task…, Run flow…, Open launch layout and Find Action. Install a local folder or `.zip` in Settings → Plugins or with `terminator-hook plugin install|list|remove`. A plugin runs no code, nothing is downloaded, and a plugin stays off until you enable it after you read every command it holds. A changed plugin is off again. A project marked not trusted refuses plugin tasks, flows and layouts.
- Devices tool window (tool stripe, Find Action): lists running Android devices and emulators (`adb`) and booted iOS simulators (`xcrun simctl`, macOS), with a live screenshot of the selected one while the tool shows. On Android a click taps the screen, Back, Home and Recent apps press keys, and Type text sends text; on iOS, Open URL. Input goes only on these clicks. A missing `adb` or `xcrun` shows a hint. Terminator never boots, installs or stops anything.
- `terminator-hook mcp` has the device tools `device_list`, `device_screenshot`, `device_tap`, `device_type` and `device_key`. They are refused until Settings → Agents → Allow agents to control devices is on (default off). The Devices tool shows "agent controlled" on a device for a minute after an agent used it.
- New task on an SSH host. New task has a Where choice: Local, or a saved SSH host whose folder is a Git checkout (checked over SSH when you pick it). Create runs one `git worktree add` on the host beside its folder (20-second cap), saves the new folder as an SSH host entry with the same connection, Mosh and Terminal command, opens a terminal there and types the agent command without Enter. A host without a Terminal command shows that the agent stops when the connection drops, and offers a box to set the new entry's Terminal command to `tmux new -A -s <task>` (only when tmux is on the host; nothing is installed or written on the host). The Worktrees page lists these remote task worktrees read-only (branch, last commit, uncommitted changes); Apply to source and Remove stay local. Needs a session service with `ssh-worktree-v1`; older ones offer Local only.
- Phone page (off by default): Settings → Notifications → Phone page serves a small page on 127.0.0.1 that you reach through your own tunnel (Tailscale, ssh -L, Cloudflare Tunnel). Pair a phone with a one-time code (text and QR, 5 minutes); it lists waiting agents, shows a read-only Peek of the screen, and can Dismiss, Snooze or type a one-line reply without Enter. A reply to a notice that changed is refused. Notice text is a separate opt-in. `terminator-hook remote pair|devices|revoke` does the pairing from a terminal. Needs `remote-reply-v1`.
- Offline dictation in the prompt composer. Click the mic button to record and again to stop; the text goes into the draft at the caret as one undo step. Esc cancels. Dictation never sends the prompt, never writes to a terminal and never presses Enter. Speech to text runs on this computer with whisper.cpp; audio stays in memory and is never saved or sent, and recording stops after 2 minutes. Release packages bundle the `ggml-base.en-q5_1` model (about 60 MB, checked by SHA-256 at package time); the app never downloads one. Settings → Dictation shows the model, the language and the status, and Choose model file… sets another model. Bind push-to-talk in Settings → Keymap (unbound by default; it works only in the composer). macOS asks for microphone access on the first recording.
- A flow step's `prompt` is now the last argument of its command, so the agent starts with the prompt immediately. Before, the prompt was typed only after the agent's first hook report. The command must take the prompt as its last argument (Claude Code and Codex do).
- Run flow… starts the flow runner as a background process with no terminal tab. It continues when Terminator closes. The Flows tool window and the Agent track show the run, and Cancel there stops it. A runner that cannot start (for example a flow file that is refused) shows its error.
- A Claude Code flow step with a `prompt` runs as a background process of the flow runner, with no terminal tab (`claude -p --output-format json "…"`): it does the prompt and ends, and the end of that process ends the step, so the step needs no agent hooks. The Agent track shows the agent's own tokens and cost, opens its answer, and copies its session ID (`claude --resume ID` opens the conversation). The end or Cancel of a run stops these processes. It cannot ask for a permission there, so give the permissions in the step's command (for example `claude --permission-mode acceptEdits`) or in the Claude Code settings. A step without a `prompt` stays interactive.
- The Agent track is now a workspace tab: it stays open when you go to another tab, and you can split it beside terminals. The tool stripes have a Track button (pinned on the left stripe) that opens or shows it.
- Narrow Settings show one Section menu above the form in place of the wrapped section tabs.
- Settings search never shows a section heading without a matching row. "font size" now finds Appearance → Interface size, and Interface size no longer hides when the search misses Density.
- Git panel: when something is staged but Commit cannot run, the readiness line says why (for example "Write a commit message").
- The active workspace tab has a thicker accent underline and a semibold title, so a red accent does not look like an error mark.
- Agents inbox card: a labeled Peek action opens the read-only screen peek (same as Space). Pin, Mark read/unread and Snooze moved to the card menu (right click); the keys Space, P and U stay. On a narrow sidebar Peek shows only its icon.
- Find in Files: the File mask / Exclude row folds behind a filter toggle on the query row. When it is folded, the set filters show as a short chip beside the query; a click opens the row. The app keeps the open state while it runs.
- Close tab names the running sessions (the first 8, then "and N more").
- Remove worktrees lists the branch and checkout path of each worktree (the list scrolls when long).
- Fixed: Replace in Files wrote a file that changed since the search when the change was not on a hit line (for example a new line at the end). Any change to the file now stops the replace before any write.
- Fixed: Replace in Files stops as soon as a file has more matches than the limit, and counts columns in one pass per line, so a long line with many matches no longer takes a long time.
- Fixed: Local History stopped recording a project for good when its folder could not be watched (for example a folder made later). The session service now tries such a folder again once a minute and logs the failure once.

- Flow gate options, branches and review loops. A gate can set `options = ["ship", "rework"]` (2 to 8 names): it then has one Approve button per option (the Flows tool window, the gate's card and the run strip), or `terminator-hook flow approve RUN STEP --option NAME`; Reject stays, and a gate without options works as before. A step can set `when = "GATE.OPTION"` (the gate must be in its `needs`): it runs only when that option was chosen, else it shows as "skipped". A step whose needed steps were all skipped is skipped too; a skipped step counts as ended. A step can set `loop_to = "STEP"` with `max_rounds = N` (2 to 10, STEP must be an earlier step it needs): when it is done before its last round, STEP, this step and the steps between them start again as the next round in new terminals (old terminals stay), with the loop step's note given to STEP's prompt. The steps show "chose ship", "when review.ship" and "round 2 of 3". The editor's inspector edits options, the condition and the loop; cards show them as chips, a loop is a dashed wire, and the plan (Preview, Export) lists them. All new keys are strict: a wrong option, an unknown gate or option, a loop to a step that is not earlier, or two loops that share a step is a file error.

- Flow editor: a card that grows (a run's note, Retry, a badge) moves the cards it would cover down, so cards never overlap; the move is a layout change only. With more than one failed step, the run strip has one "Retry STEP" button for each. The flow plan (Preview, Export) lists the run inputs.

- Flow Retry and stall badge. After a step fails, the flow runner waits instead of ending: Retry (the Flows tool window, the failed card and the run strip of the editor, or `terminator-hook flow retry RUN STEP`) starts the step again as its next attempt in a new terminal, the steps after it wait again, and the run goes on. The old terminal stays. Cancel ends the run; `flow run --end-on-failure` ends it at the first failure as before. Retry is refused when the run's runner is gone. A retried step shows "attempt 2". A display-only badge shows "no activity N min" on a running step whose agent sent no hook report for a set time (Settings → Agents → Flow stall badge, default 10 min, 0 is off) and "exited (no report)" on a step whose terminal ended with no report. Both read only hook and session state, never terminal text.

- Flow run inputs: a flow file can declare `[inputs.NAME]` (optional `description` and `default`; no default means required) and use `{{inputs.NAME}}` in commands, prompts, gate messages and rules. An unknown placeholder or an input that is not declared is a file error. `terminator-hook flow run NAME --set NAME=VALUE` (repeatable) gives the values; a missing required value refuses the run before anything starts. In a command, each value is one shell-quoted word, so a value cannot add shell syntax. Run (Run flow…, the Flows tool window, the editor) asks for the values in a small form first. The values show in the tool window's run row, the editor's run strip and `flow context`. The editor's inspector (beside Rules) adds, edits and removes inputs.

- Flows UI redesign. The flow editor has an inspector at the right (the selected card's fields, or the flow rules), a toolbar with Step, Gate, Rules, Preview, Export and a filled Run, and cards that show the command as a chip, two lines of the prompt and the step's state. A flow file that does not parse shows its error and line in a card. The Flows tool window lists the runs that need you first, then each run with a progress bar and its steps, then the flow files; Run flow… shows the flows with their step count. One state look (icon, color, words) is used in the tool window, on the cards, pins and wires and in the run strip; "not started" is readable. The flow tab and Run flow… use the Workflow icon. Fit to view never zooms below 85%: a large flow shows its first cards and you pan to the rest. A flow that fits the pane at 85% also fits beside the open inspector (with a smaller zoom), so no card is cut off behind it. A done step is a quieter green than a running one. The Flows tool window and the editor also show older runs that did not end, a step's `flow report` ends it also while the session service does not answer, and a signal that comes before the runner's first write still ends the run as cancelled (no empty run folder). New keymap actions for the canvas: Remove selected cards (Backspace on macOS, Delete on Linux; the other key works too), Duplicate card (Cmd+D on macOS, Ctrl+D on Linux) and Fit to view (F).
- `terminator-hook ctl send TEXT --enter` (and the MCP `send` tool with `enter`, and the `inbox` reply) now presses Enter in a second write. Claude Code took text and Enter in one write as a paste, so the prompt stayed in its input box.
- Native flow editor: New flow… (the new-tab menu, the Flows window) and Edit open a flow in a workspace tab with a node graph. The tab stays open when you go to another tab, and Float window moves it to its own window. A card is a step (ID, command, prompt, folder, worktree) or a gate, and a wire is the order. Drag between the dots on the card edges, or use the After row of a card (a chip removes a wire, "+" adds one). A click on a prompt opens a dialog with large fields. Right-click the canvas, a card or a wire for more. Save checks the flow and writes `.terminator/flows/NAME.toml`; a wrong flow shows its error and writes nothing. A flow with changes that are not saved stays in memory when its tab closes. The editor never runs a flow.
- Flow rules: `rules` in a flow file (Rules in the editor) is the global rules text of the flow. The flow's agents get it with their prompt.
- Flow export: Preview shows the plan as Markdown; Export copies the plan or the flow file text, or saves the plan as `NAME.md` beside the flow file. The plan names the flow file and has the order of the steps as a Mermaid flowchart.
- The flow editor shows the newest run of its flow: each card has the state of its step, a gate that waits has Approve and Reject, and Show terminal goes to the step's terminal. Run in the toolbar starts the saved flow, and the app stays on the editor's tab during that run until you go to a different tab.
- A flow step that waits for its agent's first hook report says so on its card and in the Flows tool window, with the 2-minute limit and the need for installed hooks.
- The flow plan preview uses the app's Markdown view.
- Run in the Flows window opens the flow's tab, starts the run and stays on that tab. A banner below the toolbar says where the run is: its state, the steps that are done, and what the step that runs waits for.
- The Flows window shows one card per flow, with Edit and Run at its right end.
- Fixed: Run from the flow editor or the Flows window did not start the run, because the editor took the tab back before the runner command was typed. The runner tab now stays in view until the command is typed. The banner says "Starting the run…" until the new run shows, and the banner of an ended run has a close button.
- A flow run whose runner is gone (its terminal was closed, or it was killed) no longer stays "running": a closed terminal ends the run as cancelled, and a run with no live runner shows as "stopped (runner gone)", takes no answers and can be removed.
- The flow editor finds its run by the flow file, not by the flow's display name.
- A flow step with `worktree` works on a second run: it uses the worktree of the earlier run again when that is still the same repository's checkout on the same branch. One flow cannot name a worktree two times.
- A moved card in the flow editor is a layout change ("Layout not saved") and keeps Run on. Run does not start while the flow's editor has content that is not saved. Quit asks about flow editors with content that is not saved.
- The Flows tool window shows only the newest run and runs that did not end as open; older ended runs are one line. An ended run has Remove, and the panel menu has Clear ended runs.
- The editor's dialogs are modal: in the center, with the input; a click outside, Esc or Done closes one.
- Flows: a strict TOML file in `.terminator/flows/` lists steps for agents with `needs` and human gates. Run flow… (the new-tab menu, Find Action, the Flows tool window) or `terminator-hook flow run` starts it only on an explicit Run, after the project trust answer: one new terminal per step, with Enter on the step's command and prompt. The Flows tool window shows each run and has Approve, Reject, the answer to an agent's question, and Cancel. A step's agent uses `terminator-hook flow context`, `flow report` and `flow ask` (also MCP tools); `terminator-hook flow skill` prints a skill file for agents. Step state comes from hooks and the step's own report, never from terminal text.
- The Player view has a new layout: a now-playing block (cover tile, title, playlist and track position, spectrum), the seek bar with both times on one row, one round Play/Pause button between Previous and Next, and the volume beside the Equalizer. The Files / Radio switch has labels and is in the header. The playlist shows its name (click to change the playlist), the track count and the total time, and marks the playing track. The Stop and Add files toolbar buttons are removed; Add stays in the playlist footer.
- Add SSH hosts is one page in three steps: a Host field and your `~/.ssh/config` hosts as cards to tick (Advanced holds the rest), a checklist per host (config, host key, sign in, host check), and a Ready step with the tools found on the host, Mosh only when mosh-server is there, the project folder, and the shell lines that let the Explorer follow the terminal. Host keys are trusted inside the checklist. With an updated session service, password, passphrase and one-time-code prompts show in the page (`ssh-askpass-v1`); answers go only to ssh and are never saved. Nothing is installed on the host.
- The SSH Explorer follows the focused SSH terminal's folder when the remote shell sends OSC 7. A pin keeps the root fixed; a terminal on another host or outside the project folder is not followed. "Follow the focused terminal…" shows the lines for zsh, bash, fish and tmux.
- Agent sessions… (Find Action, History's resume menu) lists the past Claude Code and Codex conversations of the selected local project: title or first prompt, agent and date, with a filter. Enter or a click opens a new terminal in the project folder and runs the CLI's own resume command (`claude --resume <id>`, `codex resume <id>`). The list is read off the GUI thread from the head of the CLIs' own files (bounded in files, bytes and time); nothing is written there (#314).
- The start panel lists a missing Neovim (or editor program) and Git with their install command (PATH is checked off the GUI thread). Find Action lists single Settings rows (for example Settings › Terminal › Font size) and opens Settings at that row. A dialog opened by a key opens centered on the focused pane; a dialog opened by a click keeps the pointer position.
- A Welcome page on the first run joins the setup steps: add a project, hook Install for each agent found on PATH, the keymap, SSH host import and a short Agents inbox tour. After an update, What's New shows this changelog's section for the new version (bundled, no network). Find Action reopens both.
- Settings → Appearance can import a Ghostty or kitty theme file or an iTerm2 `.itermcolors` file into the colors (Apply saves it), and Follow OS appearance picks one preset while the OS is light and one while it is dark (`follow_os_theme`, `light_theme`, `dark_theme` in `config.toml`).
- Tasks: Run task… (Find Action, project menu) lists named commands from `.terminator/tasks.toml` in the project and from `tasks.toml` next to `config.toml`, and Rerun last task runs the last one again. A Run opens a new terminal in the project and runs the command; a command that names an agent, or a task with `enter = false`, is only typed. Project task files wait for the project trust answer.
- Native editor language servers for Go (gopls), C/C++ (clangd), Java (jdtls), Lua (lua-language-server), Bash (bash-language-server), Ruby (ruby-lsp) and PHP (intelephense), and user-defined servers in Settings → Languages (file types, command, arguments). Nothing is bundled or downloaded; a missing server shows its install command, and every server still waits for the project trust answer.
- Mermaid edge labels fill with the pane color (no gray box; dark panes use the dark theme), Mermaid files show no word counts, numeric CSV/TSV columns are right-aligned, the status bar says "1 session running", and the Resume chip shows "Resume ?" (no Enter) when presence is unverified.
- Sessions, tabs and projects: multi-select session rows (tile, move, close),
  Open in split and drag a session onto a pane, Next/Previous tab keys,
  middle-click and Close editor tabs, pinned projects, Manual project order,
  folder drops on the project list, clickable status-bar agent counts, Mark
  all read, and the macOS Dock badge.
- Terminal OSC 8 hyperlinks open their URI (file:// URIs open the local file),
  and link menus add Open in browser tab and Copy link. Browser tabs search
  non-URL address text, zoom (⌘=/⌘-/⌘0), find in page (⌘F), reopen closed tabs
  (⌥⌘T), open status-bar ports in a tab, and have optional developer tools.
- Terminal tabs show the program's window title as a subtitle and tooltip (`terminal-title-v1`; a named tab keeps its name), a dot for unread completed agents, and a Resume chip in the pane caption when a stopped agent can resume in that shell.
- CSV and TSV files open in a read-only table tab with sortable columns and a
  row filter, and `.mmd`/`.mermaid` files preview as one diagram; Mermaid
  diagrams pan and zoom with Fit and 100%.
- Windows and Linux show an "Update vX" status-bar chip with release notes and Skip this version; Installation details adds Open logs folder, Copy diagnostics and Report a problem…; Linux gets a tray icon with the agent menu (GNOME needs the AppIndicator extension).
- Agent presets and launchers: Settings → Agents keeps named agent commands,
  and the **+** menu, Search Everywhere and New agent session… (⌥⌘N) open
  "New terminal with <agent>" for each preset and installed agent. The
  command is typed without Enter. The New task form can pick one too.
- Settings → Appearance has a Terminal font choice (installed monospace
  families, for example a Nerd Font for prompt glyphs) and a CJK fallback font.
  A missing saved family shows a warning and keeps the bundled JetBrains Mono.
- JetBrains keys work in every pane, terminals and Settings included: double
  Shift (Search Everywhere), ⇧⌘A (Find Action) and ⇧⌘O (Go to File). ⌘E is
  now Recent Files everywhere, and Toggle IDE mode moved to ⌥⌘E. Saved
  bindings that are still at the old defaults move once; changed bindings
  stay. On Linux a focused terminal keeps Ctrl+E and Ctrl+Shift+A.
- Tool window keys: ⌘1 Explorer, ⌘6 Problems, ⌘7 Structure, ⌘9 Git (Alt+digit
  on Linux), ⌥F12 terminal and ⌥F1 Select In. A key shows and focuses a hidden
  tool window, and hides it when it has focus. Esc goes back and never reaches
  a terminal.
- Find Action lists the native editor commands with their keys (for example
  Duplicate Line or Selection ⌘D) and the Git commands. The Git commands have
  no default keys.
- Find in Files (⇧⌘F) and Replace in Files (⇧⌘R) open from every pane, Search
  Everywhere, the editor menu and Explorer folders. They have keyboard control,
  a preview, results that stream in, file masks and Exclude globs. Replace in
  Files shows each change before it writes, with a checkbox per file and per
  line, and `$1` groups in regex mode. Rename terminal moved to ⌥⌘R, so ⇧⌘R
  is only Replace in Files; a saved binding still at ⇧⌘R moves once. On Linux
  a focused terminal keeps Ctrl+Shift+F for terminal find.
- Explorer Contents search hits open at their line. Go to File accepts
  `file:line` and `file:line:column`, and lists dotfiles that Git does not
  ignore. Find in Files and Go to File skip version control folders such as
  `.git` and `.svn`.
- Native editor: a save sends `didSave` to the language servers, so
  rust-analyzer checks again and Problems, underlines and counts update.
- Native editor completion shows a docs panel, the parameters and type on each
  row, and auto-imports. Snippets keep their placeholders: Tab and Shift+Tab
  move between them.
- Native editor Quick Documentation: rest the pointer on a symbol, or press F1,
  to see its docs and the problems at that spot in one popup. Settings →
  Editor → Documentation turns the mouse hover off.
- Native editor: Undo and Redo move the caret to the change. ⇧↩ starts a new
  line below the caret line, and ⌥⌘↩ starts one above.
- Native editor indentation follows `.editorconfig` and the indentation the
  file already uses. A save applies `insert_final_newline` and
  `trim_trailing_whitespace`, but never while Redo is possible.
- Native editor: a file opens again at its last caret, scroll position and
  folds, also after a restart and from Recent files.
- Git: Commit and Push run in the background with a spinner and Cancel. The
  20-second limit is gone; a failure shows the end of the hook output. Cancel
  sends Ctrl-C first, so Git and hooks can clean up, and stops the run after
  5 seconds. Hook output above 8 MiB no longer fails the commit.
- Git: while a commit runs, the actions that can change it in that repository
  wait. Staging and unstaging (Git panel, Stage All, diff tabs, editor gutter,
  Mark resolved), Discard, Shelve, Unshelve and Drop wait until the push
  starts; the branch switch waits until the push ends. Their controls show
  "Wait for the commit to finish". A stage sent just before Commit lands
  before Git commits. Reads, Explorer file operations and other repositories
  are not blocked.
- Git Log draws a commit graph with branch, remote and tag labels.
- Git Log filters: message or hash, branch, user, date and path. Typed text
  loads after 0.4 seconds, and the old list stays until the new one is ready.
- Compare with… a branch, remote branch, tag, typed revision, or a commit from
  the file history. It opens the read-only native diff. A renamed file is
  compared with the name it had in that revision.
- Toolbars use one icon size per row. The native editor header row is gone:
  the status bar shows the file path and the symbol at the caret, and a
  Markdown file has a floating Edit / Preview / Split toolbar. Tabs show the
  file-type icon, a dot for unsaved changes, and a folder hint when two tabs
  have the same name. The Explorer file menu no longer shows wrong keys.
- Text sizes and corner radii come from one shared scale (13 pt base, like
  JetBrains). Count and kind badge letters are 11 pt. The Find in Files and
  Find Usages previews show code at 12 pt, the same size as their line
  numbers.
- Explorer: a moved or deleted folder (for example a removed Git worktree)
  shows "Folder not found" with Locate Folder…, Remove Project and Retry, not
  the Privacy hint. If the focused terminal's folder is deleted, the Explorer
  shows the project folder with a note. A folder pick always shows a result.
  The sidebar marks a project or worktree whose folder is missing.
- IDE mode defaults to full-height sidebars, so the terminal strip stays in
  the center column. The status-bar columns button (left of the strip
  hide control) and the command palette entry "Toggle IDE sidebar height"
  switch the strip back to full width under both sidebars. The choice is
  saved in `ui-preferences.json` and in named layout presets.




- Removing ntfy settings no longer traps Apply: clearing the channel
  switches the toggle off, and a disabled toggle saves regardless of
  leftover field contents. Re-enabling still requires a valid channel.
- Settings survive damage: an unreadable store is quarantined
  (`state.corrupt-*`) and the daemon starts with defaults instead of dying;
  stored settings that fail validation reset to defaults with a degraded
  notice. A panicking request kills at most its own connection, and shared
  locks recover from poisoning instead of cascading the failure.
- ntfy phone pushes are time-gated: repeats from one agent run and state
  are held back for 60s, and any push holds back every other push for 15s,
  so bursts buzz once. The Agents inbox still records every notification.
- Agents inbox rows fold all pending notices from one agent run into a
  single card ("Terminal 3 · 3 events", hover lists each). Read, snooze,
  and dismiss apply to the whole row; Go navigates once.

- macOS menu-bar item opens a pending-notifications menu: each entry jumps
  straight to its waiting agent's terminal (same as the inbox Go button),
  with Show Terminator below and a "No pending notifications" placeholder
  when empty. The left agent bell and the IDE status-bar bell now share one
  waiting/unread count helper; both sidebars already render the same Agents
  inbox state.

- Header is a single 40px drag band again: the workspace tab strip moved
  into its own center-only row beside the sidebars, so both sidebars run
  full height. Tabs stay below the native drag band, so tab-reorder drags
  still never race window moves.

- IDE mode toggle (header switch, `command+E`, command palette): pins both
  sidebars on, adds a bottom terminal strip bound to the active shell
  session, and mirrors the player transport plus the agent notification
  bell in the status bar. Pure GUI view state in `ui-preferences.json`;
  sessions, saved layouts, and older daemons are untouched. IDE mode is
  session-only and always opens off; the bottom strip is a full terminal
  dock (tabs, splits, drag-reorder) sharing the main dock's viewer, with
  its own per-project layout persisted GUI-locally. Splits follow the
  focused dock; editors and new workspace tabs stay in the main dock.
  Strip sessions never appear as main-dock tabs, so each terminal renders
  exactly once (previously both views drove the same PTY and doubled
  input). Navigation (sidebar, palette, agents) reveals strip sessions in
  the strip.

- Main-thread panics write a crash log under the data directory
  (`crashes/`) and the GUI shows a dialog with that path before quitting.
  Terminal sessions keep running in the daemon.

- Settings and Player open as the main pane between the sidebars, not as
  floating popups. Each is a singleton: hide (workspace tab, new terminal,
  open file/session) keeps the instance; reopen shows the same view.
  Settings Cancel discards. Hiding Player does not stop audio.
- Use less GUI RAM: snapshot only the visible terminal grid (keep 10k
  scrollback in the live emulator), paint style runs instead of per-glyph
  shapes, cap the font atlas at 4096, and downscale image previews to 4K.

- Top-level tab right-click: close all tabs to the left/right, add a tab to
  the left/right. Close left/right reuses the existing per-tab keep-running,
  idle, and unsaved-editor prompts; Cancel stops the rest.

- Terminal left-drag always selects host text, including in nvim and
  full-screen agents that enable mouse reporting. Wheel still goes to the
  app. Empty Cmd/Ctrl+C no longer clears the clipboard. Dragging is cheaper
  (no full-grid clone until output changes).

- OpenCode Agent Hooks forward permission and question events (v1 and v2),
  matching Claude/Codex/Grok notification coverage. Repair an existing
  OpenCode install to pick this up.

- Compact Agents inbox cards to one row: a status icon, the session name,
  and go / snooze / dismiss. Hover the icon for the status meaning. Actions
  stay aligned across cards and wrap as a group when the sidebar is narrow.

- Keep creating tabs and splits if the serving generation is wrongly marked
  Retired. Catalog-active owners stay live for Create; the daemon restores
  Active and skips archive prune while sessions are still running.

- Play a system sound with desktop banners. Settings → Notifications has
  **Play sound with desktop notifications** (default on). The in-app Agents
  inbox stays silent. Older running daemons hide the control until updated.

- Open mp3/flac/ogg/wav/m4a/opus/aac in the chrome player next to the
  project-sidebar Agents bell. Playing shows title plus previous / play-pause /
  next / playlist. The icon opens a single global Player view in the main pane
  (like Settings, not a tab and not a popup). Opening it again shows the same
  instance; leftover Player tabs close. The full view is a Winamp-inspired
  stacked deck: LCD + transport, visual EQ, playlist with ADD/REM/SEL/MISC/LIST.
  Shuffle and repeat persist. Icecast/Shoutcast HTTP(S) radio shares the same
  engine (ADD url / Stations). Named playlists are global. Opening a file
  appends to the selected playlist. Audio stops when the GUI exits, not when
  the Player view hides. The player is native egui.

- Explorer always uses default viewers (html → browser, images, markdown
  preview, audio). Git sidebar click on a changed file opens the diff.

- Open HTML and http(s) in a GUI-only Browser tab (layout version 6, OS webview).
  v4 Html tabs migrate. Isolated profile. Covered panes hide the native view.

- Always show **Check for Updates…** in the application menu, matching AppDock.
  Sparkle still loads only from an installed release; other launches explain why
  updates are unavailable instead of hiding the item.
- Probe for Sparkle updates as soon as the updater can check, then every minute.
  Automatic checks default on. Do not consume the minute or get stuck while
  Sparkle is not ready.

- Forward unbound Command/Ctrl chords in a focused terminal as kitty CSI u
  (Command is Super, so Cmd+E reaches Neovim as `<D-e>`). Settings shortcuts,
  Cmd/Ctrl+C/V copy and paste, and Ctrl+A–Z control characters are unchanged.

- Ship Apple Silicon-only macOS releases. Drop the Intel slice, universal lipo,
  and `macos-15-intel` runner. The hosted DMG is `terminator-vVERSION-macos.dmg`.
  Linux x86-64 is unchanged. Local Intel source builds still compile.

- Sort the PROJECTS sidebar by name (A → Z / Z → A) or latest activity.
  The choice persists in UI preferences. Latest activity uses session, agent,
  and notice timestamps, plus restoring, adding, or creating a project.
  Selecting a visible project does not move it.

- Restart a mismatched session service from the status bar or Settings →
  Installation: confirm, then a detached helper stops live sessions and reopens
  this version. Sparkle updates still leave running terminals attached.

- Keep attention compact on the left Agents row until that inbox is opened.
  Git, Explorer, and History no longer list pending agent events. Waiting
  input and permission notices leave the inbox when the agent continues or a
  newer request replaces them.

- Default Git reviews to the native similar+syntect viewer (word-level hunks,
  syntax highlighting, Unified/Split). Settings → Diff viewer can restore Neovim
  CodeDiff. Double-click a git-dirty file to open the matching side.

- Keep release package output outside Cargo caches, reuse the native assembly
  tooling, and build only shipped binaries. Run macOS assembly independently of
  Linux builds and upload Cargo timing reports for each target.

- Keep a private helper for each daemon so app replacement or removal cannot break
  its terminal creation, shell hooks or GUI attachments. Add installation recovery
  under Settings → Updates, with live-session navigation and safe idle repair.

- Refuse worktree removal when another project's live session, editor file or
  child process uses the checkout, including symlink paths and missing cwd hooks.
- Negotiate chunked snapshots when state exceeds the 8 MiB frame limit, retaining
  all pending notifications and their details. Legacy oversized requests receive
  an explicit error; ordinary snapshots retain their existing format.
- Close both attachment directions on output failure while preserving the PTY
  for reattachment.
- Use editor-specific launch arguments in terminal-editor mode; custom programs
  receive the absolute file operand without Neovim startup commands.

- Extract settings, sidebar, dialog and workspace rendering into sibling app
  modules while retaining `App` state and daemon PTY ownership.
- Reject saved layouts with invalid pane focus or a missing main surface, report
  the error and preserve the original layout. Record retained runtime assertions
  and their invariants in the [panic audit](docs/PANIC_AUDIT.md).
- Test that clean locked worktrees refuse removal through the Git helper and
  daemon/CLI, retaining files, locks, registration and branch references. Verify
  successful removal after unlocking without deleting the branch.
- Refresh development and CodeDiff validation instructions to use `cargo xtask`.

Compatibility: additive, opt-in snapshot response framing; no dependency,
persistence-format or protocol-version bump.
Hosted macOS releases are Apple Silicon only; Intel Macs can still be built from source.
Running daemons keep their binary version until they exit; building or reopening
only the GUI does not replace them. Neovim reviews require the advertised
`nvim-review-v1` capability and Neovim 0.10+; older daemons use the built-in diff.
Image-bearing layouts use version 3; ordinary version-2 layouts remain readable,
and unknown versions are preserved without writes.
