# SSH projects

An SSH project has a name, OpenSSH connection settings, and an absolute POSIX
root path. It lives on the SSH host. The local application keeps only settings,
layouts, scrollback, and bounded read-only preview snapshots.

New terminals are daemon-owned local PTYs running OpenSSH with a remote PTY.
The remote command changes to the configured project directory and starts that
host's login shell. Splits create another SSH terminal in the project root.
Closing the GUI leaves those SSH processes running. A network disconnect ends
the SSH process; nothing restarts remote shells or adds tmux automatically.
Historical sessions are never silently restarted.

When `ssh` itself ends a running OpenSSH shell terminal (exit status 255: the
connection dropped or failed), the daemon keeps the ended record and the dead
pane shows "Connection to … was lost." with a Reconnect button. One click
opens a new SSH terminal for the same host and folder in the same pane
position; it runs only what a new terminal runs (the host's Terminal command,
for example `tmux new -A -s main`, or the login shell). Closing the pane or
reconnecting drops the old record; a daemon restart prunes it. Mosh
terminals and editors never show the bar. An older daemon prunes the record,
so the pane closes as before.

Remote projects have their own catalog collection and table. Local project
services never receive their remote root. The GUI uses a non-filesystem
identity to share existing docking code; it is not a local checkout. Remote
Explorer and Git use explicit daemon requests and never fall back to local
filesystem or Git operations. Older active daemons cannot create SSH projects.
The separate table preserves remote records if older code saves local settings.

## Mosh

Host Properties → "Use Mosh for terminals" (`ssh-mosh-v1`) runs new
terminals and editors through Mosh. The PTY runs `terminator-hook mosh`: it
resolves the host with `ssh -G`, runs `mosh-server new` over the shared
OpenSSH connection (sign-in prompts appear in the terminal), reads
`MOSH CONNECT <port> <key>`, then replaces itself with the local
`mosh-client` (`MOSH_KEY` in its environment). Nothing is installed on the
host. Requirements: `mosh-client` locally, `mosh-server` on the host, a
UTF-8 locale, and UDP 60000–61000 open to the resolved address (a
`ProxyJump` host is not used for UDP). Explorer, Git, editor control and
transfers stay on OpenSSH. Older daemons ignore the setting.

One host and path can have several saved variants (Duplicate… in the host
menu) that differ in Mosh, the Mosh server command or the Terminal command.
Two saved hosts with all of these equal are refused. Older daemons keep one
entry per host and path and select the existing one.

## New task on an SSH host

With a session service that advertises `ssh-worktree-v1`, New task has a
**Where** row: Local (when the selected project is local) or a saved SSH host.
New task on a selected SSH project picks that host. Older services show no
Where row and make local tasks only.

Picking a host runs one read-only SSH call (`WorktreeSummary`: branch, last
commit, dirty state and whether `tmux` is on the PATH). Create stays off
until it finds a Git checkout. The new folder defaults to a sibling of the
host's folder named after the branch (`/srv/app` →
`/srv/terminator-fix-login`); Advanced shows it as Host folder.

Create sends `SshWorktreeAdd`. The daemon checks that the folder is a new
sibling of the saved root and that the branch and start revision are plain
names (no leading `-`, no spaces, no `@{`), then runs one OpenSSH call
through the shared master, capped at 20 seconds:

```sh
cd -- ROOT
test ! -e SIBLING
git check-ref-format --branch BRANCH
git rev-parse --verify --quiet --end-of-options START^{commit}
git worktree add --quiet --no-track -b BRANCH -- SIBLING COMMIT
```

Every value is shell-quoted and follows `--`, `--branch`, `-b` or
`--end-of-options`; hooks are off (`core.hooksPath=/dev/null`). The SSH
call runs without the cross-generation lock, like a local worktree add. On
success the daemon saves the folder as a new SSH host entry (the source's
connection, group, timeout, Mosh and Terminal command; no layout or
forwards) and selects it. The GUI saves the start commit as the task base
(`task_bases`, keyed by the entry's identity path), opens a terminal there
(Mosh when the host uses it) and types the agent command without Enter.
`.worktreeinclude` copies, pull request heads and Apply to source are local
only.

When the host has no Terminal command, the form says that the agent stops
when the connection drops. A box (enabled only when the host has `tmux`)
sets the new entry's Terminal command to `tmux new -A -s <task>`; ticking
it is the explicit choice. Nothing is written to or installed on the host.

The Worktrees page lists SSH entries that have a task base, read-only:
branch, last commit and dirty state from `WorktreeSummary`, read off the
GUI thread every 30 seconds while the page shows. Apply to source and
Remove are local only; remove a remote worktree with `git worktree remove`
in a terminal on the host, then remove the host entry.

## Remote agents

Use **SSH Hosts → Set up remote agents** with a session service that
supports `remote-agent-v1`. Set the saved host folder to a Git checkout.
Use a trusted host with a signed-in Codex or Claude Code CLI, Python 3.9+
and Git on the SSH path. Its checkout must have the same HEAD as the
local flow project. The host account must be able to write to the parent
folder. Terminator installs no software.

1. Select **Connect with SSH** (`remote-agent-ssh-v1`) or **Connect with
   Mosh**. Complete SSH sign-in in the host setup first. SSH uses your
   OpenSSH config, with `ProxyJump` and `ProxyCommand`. Mosh needs a direct
   UDP path, the default `mosh-server new` command and a local
   `mosh-client`. The saved shell and server overrides do not apply. Each
   check requires a new code from the agent terminal.
2. Select **Codex** or **Claude Code**, a **Model** and **Start**. The model
   stays with the conversation; Default uses the settings of the CLI on the
   host. Start checks sign-in and creates a sibling Git worktree on branch `terminator/<session>`.
   The setup page shows its path. The worktree remains after the session
   ends so you can review the changes.
3. Select **Verify agent**. This sends a short model request that can
   incur a charge. The CLI must return the requested code and a
   conversation ID. Each task resumes that conversation.
4. In a local flow, give a step the command `codex` or `claude` and a
   prompt. The Machine list shows only verified agents with the agent and
   the model of the step. Leave Folder, Worktree and Racers empty. Select **Machine**
   in the editor or the run review. Assign one agent per remote step.
   **Local** is the default. Steps that depend on a race winner stay
   local. Machine selections stay with the editor tab. The flow file
   stores no machine selection. Review the prompts and select **Run**.
   You can cancel while the runner checks the saved flow, base commit
   and live sessions. Before each task, the worker checks the worktree
   folder, repository, branch and commit. The setup commit stays fixed.
   If the agent adds commits on its branch during a successful task,
   the next task uses those changes. SSH Hosts shows the new commit.
   A branch switch, a change to the commit between tasks or a rewrite
   of the branch history stops the task.
5. Select the session in **Agents → All live**, **SSH Hosts** or
   **Agent track** to open the original terminal. Type a follow-up
   after a reply. Paste keeps the text until you press Enter. If the terminal
   cannot use bracketed paste, Terminator puts the text on one line.
   The run tab shows the last report and the full saved reply. A status
   check does not reset the inactivity timer. Dependent steps get up to
   4,096 characters of each reply.

An inline worker runs in the agent terminal. It accepts structured requests
on a private Unix socket through a separate SSH call. Each request needs
a matching code that arrived through the agent terminal. Prompts go through standard input.
The worker reads Codex events one at a time. Each event or Claude JSON
response can use up to 1 MiB. The final reply can use up to 128 KiB.
Closing the window leaves the daemon and flow runner active. A refused
request fails the step and shows the reason. A lost reply shows
**Unknown**. The runner checks the original turn and never resends it.
**Cancel run** stops local tracking.
The agent can continue on the host. If a Mosh terminal ends, the step fails.
Check the worktree before you start another task.

### Agents over SSH, jump hosts and Teleport

- The agent terminal has its own OpenSSH connection: strict host keys, no
  prompts, no shared master and no escape character. Host key policy for a
  jump host comes from your SSH config.
- If the SSH connection drops, the worker finishes the turn that runs (up to
  2 hours) and keeps its result for 1 hour. The runner reads that turn and
  never sends the prompt again. The worker takes no new work after a drop:
  connect, start and verify again. Stop ends the worker and its agent.
- A host that stops all processes of a closed session (for example
  `KillUserProcesses=yes` in systemd-logind) loses the turn.
- When a status read or the first check fails on the shared master without a
  known reason, Terminator repeats it once on its own connection. Requests
  that start work are never repeated.
- Teleport: put the output of `tsh config` in your SSH config, run
  `tsh login` in a terminal, then add the host. Terminator never runs
  `tsh login` and never reads Teleport credentials. When the connection
  fails, the page shows the error of OpenSSH or `tsh` and tells you to run
  `tsh login`. Teleport itself is not tested yet; the tests use OpenSSH with
  `ProxyJump` and `ProxyCommand`.

### Remote agents as swarm workers

The New swarm form has **Workers on each computer**: this computer (1–16)
and each saved host that has an agent. `+` adds one verified agent of that
host, up to 16 remote agents per swarm. An agent counts only when its agent
and model are those of the Workers row and its base commit is the HEAD of
the local project. One agent does one task at a time, so two workers on a
host need two agents: select **Connect another agent** on the setup page
(`remote-agent-pool-v1`), then Start and Verify. Nothing connects, starts or
verifies by itself.

- **Start Swarm** is the consent to send tasks to the selected agents. The
  board, the runner and the lead stay on this computer. The host gets the
  prompt text only: the brief, the messages of the task, and the results of
  the tasks it needs. It gets no access to the board or to this computer. A
  remote agent has the permissions that its CLI has on that host.
- The runner checks an agent before each task. An agent that changed or
  ended gets no more tasks of that run.
- The runner saves the turn, then sends the prompt once. The claim has no
  lease end. After a lost connection the task stays with its agent and the
  runner polls the same turn. When the result cannot be read (the session
  ended, the host does not know the turn, or no contact for 3 hours), the
  task goes to **Blocked** with the reason. Only you can continue it, and it
  then runs on this computer. The lead cannot give it to another worker.
- Results stay on the host. The board shows the computer, folder, branch and
  commit, and tells you when the agent left changes that are not in a
  commit. Terminator does not fetch, merge or push them. All tasks of one
  agent follow each other on its one branch.
- A task runs only on the computer that has the files of the tasks it needs.
  When these are on two computers, or no agent of the swarm can work there,
  the task waits in **Blocked** and the reason names the computers. Bring the
  files to this computer, then select **Run on this computer**.
- A review runs where the change is. For a remote change it needs another
  agent on that host that matches the Reviewer row; without one it waits for
  you.
- **Stop** ends the lead and the workers on this computer. A remote agent
  finishes its task on the host, and **Resume** reads that result. Resume
  uses the agents that you selected at Start; for other agents, start a new
  swarm.
- A reply is untrusted text. The board keeps up to 4,096 characters without
  control characters, and a file in the board folder has the whole reply.
  Its first line can be `RESULT: DONE`, `RESULT: BLOCKED` or
  `RESULT: FAILED`; it changes only the state of that task.
- CLI: `terminator-hook swarm start --remote JSON`, a list of the targets
  that the daemon reported for verified agents. There is no MCP tool for it.
  `swarm status` and `swarm read` show where each task ran.

## Authentication and commands

OpenSSH config aliases (with their `User`, `Port`, `ProxyJump` and
`IdentityFile`), explicit users/ports, identity files, and an SSH agent are
supported. A blank port uses the SSH config. Every OpenSSH call for a host
shares one multiplexing master through a control socket in the runtime
directory (`ControlMaster=auto`, `ControlPersist`), so Explorer, Git,
editor control and transfers ride an existing connection.

Settings → Remote sets the keep-alive interval (`ServerAliveInterval`, default
15 s, three missed replies end the connection), how long the shared connection
stays open after its last terminal (`ControlPersist`, default 10 min) and the
connect timeout (default 10 s). They apply to OpenSSH processes the daemon
starts after the change. The section needs `ssh-settings-v1`; older daemons
keep the defaults. The command timeout (default 30 s, 5–120 s) limits one
background call (connection test, login directory, files, Git), sign-in
included; increase it for slow or distant hosts. It needs
`ssh-command-timeout-v1`; older daemons keep their fixed 5 s limit. A host can
override it in Properties ("Command timeout", blank uses the setting); the
daemon stores it with the project (`ssh-host-timeout-v1`).

SSH terminals are interactive: OpenSSH prompts in the terminal for passwords,
key passphrases and 2FA codes, and asks about an unknown host key there. The
signed-in terminal becomes the shared master, so files and Git then work
without a second login. Other calls stay noninteractive (`BatchMode=yes`).
When one fails authentication with no live master, the view says so and offers
"Open SSH terminal" to sign in there.

With `ssh-askpass-v1`, the add-hosts flow signs in without a terminal
(`SshSignIn`). The daemon runs one OpenSSH client with the shared control
socket and without `BatchMode` (host keys stay strict), command `true`, so it
becomes the master and stays after `true` exits. `SSH_ASKPASS` is
`terminator-hook` with `SSH_ASKPASS_REQUIRE=force`; `TERMINATOR_ASKPASS_SOCKET`
names a private socket (0600, runtime folder, one per sign-in). Each prompt
goes from the hook to that socket; the GUI polls it (`SshSignInStatus`) and
shows OpenSSH's prompt text with a hidden field. The answer goes back
(`AnswerSshPrompt`, a redacted `Secret`), the hook prints it for OpenSSH, and
nothing is saved, logged or put on a command line. Cancel or a closed page
answers none, so OpenSSH stops. One sign-in per master; it ends after five
minutes. A live master answers at once.

When a project probe, Explorer, Git or transfer call meets an unknown host key,
the daemon scans the host (`ssh -G`, `ssh-keyscan`) and the GUI shows the
SHA256 fingerprints for confirmation. "Trust and connect" rescans and appends
the key to the configured known-hosts file (or `~/.ssh/known_hosts`) only if
the host still presents exactly the keys shown. A changed host key is never
trusted automatically: the dialog shows the new fingerprints and the
`ssh-keygen -R` command to run after you have verified the change. The daemon
also refuses `TrustHostKey` while the known-hosts file holds a different key of
the same type for that host, since OpenSSH would accept either line. This needs
a daemon advertising `ssh-hostkeys-v1`.

Agent/X11 forwarding, local commands, and port forwards from SSH configuration
are disabled; only the project's own forwards (below) are set up. Local
Terminator session tokens and routing variables are removed from SSH child
environments. They are not forwarded or installed on the host. Remote agent
lifecycle hooks are not provided by this feature.

Remote text editing runs Neovim on the SSH host, with that host's configuration.
Save/close checks use a private per-session remote Neovim socket over SSH. An
unavailable editor state remains unknown; it does not permit a silent discard.
The remote host needs a POSIX shell, Git for the Git pane, and Neovim for editing.

## Files and Git

Explorer lists files through SFTP, with a 1000-entry limit. Preview reads are
limited to regular files of 2 MiB or less. SFTP paths are canonicalized and
must remain inside the configured project root. Interactive SSH shells retain
the SSH account's normal permissions; the project root is not a shell sandbox.

The Explorer follows the focused SSH terminal's folder when the remote shell
reports it with OSC 7 (`ESC ] 7 ; file://host/path`). The GUI PTY reader takes
the sequence out of the stream and keeps the newest one per terminal. The
Explorer moves only when the focused terminal or its report changes, so a
folder clicked in between stays. A report from another host than the
terminal's first one (a nested `ssh`) or outside the project root is not
followed, and the header says why. The pin button keeps the root fixed. The
report is display only: it never feeds lifecycle, presence or a write. Mosh
does not pass OSC 7. Without a report, "Follow the focused terminal…" shows
the lines for zsh, bash, fish and tmux to copy; Terminator never writes them
to the host.

Images, HTML, audio and Markdown previews use explicitly downloaded read-only
snapshots in the app's private data directory. Markdown snapshots are read-only;
choose Open in SSH editor to edit the remote file. HTML dependencies are not
mirrored. Remote Markdown file links and local images are disabled in snapshots;
use Explorer to open linked files. Open as text runs the remote editor instead of a special viewer.

Git status and diffs run on the host. Diffs compare HEAD/index/worktree snapshots
in the existing native viewer. Remote diffs cannot stage, discard, or write
files. Use the SSH terminal for Git mutations. Remote filesystem operations,
Git reads, and editor control have bounded process/output deadlines.

## Uploads and downloads

With a daemon advertising `ssh-transfer-v1`, Explorer's toolbar upload button
(and "Upload into this folder…" on a folder) picks a local file and uploads it
into the current folder under its own name. "Download…" on a file saves it to a
new local file. Files dropped on the window while a project's Explorer is shown
upload into its current folder. Native pickers run off the GUI thread.

Transfers run in the daemon as background jobs over SFTP through the project's
OpenSSH master; the request that starts one returns at once, and the GUI polls
progress every 500 ms while it runs (at most two per project, one hour each,
files up to 1 GiB). Remote paths are canonicalized and must remain inside the
project root. Uploads write a create-new temporary file beside the destination,
fsync it and publish it with a hard link, so an existing remote file is never
replaced (the server must support the hard-link and fsync extensions).
Downloads refuse an existing local destination before connecting and publish
with a no-clobber rename. Choosing "Replace" in the save dialog does not
overwrite: the transfer fails instead. SSH failures are classified like other
calls (sign-in, host-key trust). Progress lives in daemon memory; transfers
started by an earlier daemon generation are not shown. A project cannot be
removed while a transfer runs. VNC SFTP transfers share the same code.

## Hosts sidebar and SSH page

The Hosts tool lists SSH projects in collapsible groups (state kept in
`ui-preferences.json`), each row showing `user@host:port · root · last
connection`. The History toggle sorts each group by last connection instead of
by name. The dot is green while `ssh -O check` finds a live OpenSSH master on
the project's control socket; the check runs off the GUI thread every 10
seconds, only while the sidebar or SSH page is visible. The terminal icon (or
a double-click on the name) opens a terminal; the row menu holds Properties,
Duplicate, Set group, Port forwards and Remove. Up/Down in the filter field
move a selection; Enter opens a terminal on the selected or first match.

Opening the Hosts tool (or "Show all hosts" in its header) shows the SSH page
in the main pane, like the VNC page: an address bar, group chips, Import…, a
List/Grid switch, and saved hosts as cards with a "New host" card. Typing
filters the cards. Enter or Connect on a typed `host`, `user@host`, `host:port`
or `user@host:port` opens a terminal on the matching saved host, or opens Add
SSH hosts with the address filled in. Double-click or Enter on a card opens a
terminal; its menu holds Open terminal, Properties, Duplicate and Remove.

New host and Import… open Add SSH hosts on the SSH page, in three steps:

1. Choose: one Host field and the `~/.ssh/config` aliases with no saved
   project as cards to tick. Advanced holds name, user, port and key file
   (one host only), and group, command timeout and terminal command (every
   chosen host).
2. Connect: a checklist per host, one host at a time. Read SSH config, Host
   key (an unknown key shows its fingerprints with Trust and continue; a
   changed key is refused with the `ssh-keygen -R` command), Sign in (keys
   and agent first; then the prompts above with `ssh-askpass-v1`, else the
   reason), Check the host. Skip this host and Back are always there.
3. Ready: the login shell and git, nvim and mosh-server found by the probe
   (`Reply::Probe.tools`, a read-only `command -v` check; older daemons omit
   it), Use Mosh only when mosh-server is there, the project folder (blank is
   the login directory; a changed one is probed first), and the OSC 7 lines.
   Add host or Add and open terminal.

Properties and Duplicate open SSH host Properties on the SSH page (like
VNC Properties): host (any name, with an optional menu of `~/.ssh/config`
aliases), port and user, name, group, remote path ("Login directory" probes
it), and folded key files (`~/` expands to the home directory). Adding a new
host with a blank remote path probes the login directory first and adds the
host there. For a host that is not a config alias, `ssh -G` runs off the
GUI thread and the page shows what `~/.ssh/config` sets for it. "Test
connection" probes without saving. Errors carry the same one fix button; for a
sign-in error it saves and opens a terminal. Saving an existing project sends
`UpdateRemoteProject` (`ssh-edit-v1`): name and group always change; a new
host, user, port, keys or root is refused while the project has live
terminals, VNC sessions, transfers or active forwards, and afterwards stops the
old OpenSSH master unless something else shares it. Layout, forwards and the
last-connection time are kept. Duplicate copies a project without id, layout or
forwards; saving a copy with the same host and root is refused. The daemon
records `last_connected` when an SSH shell starts (`ssh-edit-v1`).

Grouping and removal need a daemon advertising `ssh-hosts-v1`. Removal is refused while the project has live terminals, VNC sessions or running transfers, and it stops the project's OpenSSH master unless another project or live session uses the same socket.

## Port forwarding

An SSH project can save up to 32 local forwards (`local port → remote host:remote
port`, the remote host as seen from the SSH host). Listeners bind `127.0.0.1`
only; wildcard or other bind addresses cannot be configured. Forwards are edited
and switched on or off per forward in the Hosts sidebar (globe icon) and in the
project's Info view. This needs a daemon advertising `ssh-forwarding-v1`.

Starting a forward sends `ssh -O forward -L 127.0.0.1:lp:host:rp` to the
project's OpenSSH master (`-O cancel` stops it). With no live master, the daemon
starts a batch master (`ssh -fN -oControlMaster=yes`), which needs key or agent
authentication; otherwise sign in through an SSH terminal first and retry. Such a
dedicated master has no idle timeout and is exited when its last forward stops,
unless a live terminal or VNC session joined it. A master started by a terminal
keeps its `ControlPersist` (Settings → Remote); idle forward listeners do not keep it
alive. Forwards end with their master, and status (rechecked with `ssh -O check`
every 10 seconds while forwards are shown) reflects that. A local port already
in use is reported before the forward is requested.

`ClearAllForwardings=yes` stays on every connecting client, masters included:
OpenSSH applies it once to forwards from configuration and the command line,
and later `-O forward` requests are handled by the master regardless. Only the
`-O forward` client omits it (and reads no configuration), since there it would
drop the `-L` before sending.

Forwards marked "Start when a terminal opens" are started after a terminal for
the project signs in (waiting up to two minutes); failures show under the
forward. Active-forward tracking is in memory: a forward started by an earlier
daemon generation still listens but shows as stopped until it is started again,
which adopts it. A server with `AllowTcpForwarding no` accepts the listener but
refuses each connection.

## Local fixture

```sh
bash scripts/ssh-project-fixture.sh start
bash scripts/ssh-project-fixture.sh status
bash scripts/ssh-project-fixture.sh stop
bash scripts/ssh-project-fixture.sh rekey [ssh-project|ssh-project-pw]
bash scripts/ssh-project-fixture.sh down
```

The start command prints the connection settings. Defaults:

- Host: `127.0.0.1`, SSH port: `15932`, user: `developer`.
- Root: `/workspace/project`, stored in a Docker named volume.
- Disposable client keys: `$SSH_PROJECT_FIXTURE_KEY_DIR`, or a temporary folder.
- Known-hosts data is copied from the controlled container, not blindly trusted
  from a network key scan.
- A second service, `ssh-project-pw` on port `15933`, sets
  `PasswordAuthentication yes` (user `pw`, password `pw`) and
  `AllowTcpForwarding local`. `developer` keeps key access there, and the
  container serves `marker.txt` on its own `127.0.0.1:8000` for forward checks.
- `SSH_PROJECT_FIXTURE_PROJECT`, `SSH_PROJECT_FIXTURE_PORT` and
  `SSH_PROJECT_FIXTURE_PW_PORT` select the Compose project and ports.

`rekey` replaces a service's host key and restarts it, leaving the printed
known-hosts file stale, so the next connection reports a changed host key.
`down` removes the containers and their volumes.

The container has Git, Neovim, test files, a modified tracked file and an
untracked file. It uses an unprivileged SSH account and publishes only localhost.
No host repository is mounted. The fixture is limited to one CPU, 512 MiB, and
128 processes. Stop preserves fixture data and host keys; no production server,
user SSH configuration, or installed app is modified.

## Testing

`cargo xtask ssh` is the opt-in live check. It needs Docker and OpenSSH; without
them it prints why and exits successfully (`--require` makes that a failure).
It is never part of `cargo test` or `cargo xtask integration`. Build the
workspace first (`cargo build --workspace --locked`). It starts its own fixture
copy on free ports under a unique Compose project and an isolated daemon, then
checks, over the daemon's IPC:

1. A probe with an empty known-hosts file fails with `UnknownHostKey`.
2. `ScanHostKey` reports the container's fingerprint; after `TrustHostKey` the
   probe succeeds.
3. Twenty list/read/Git calls open no new sshd connection (counted from sshd's
   `Connection from` log lines): they reuse one ControlMaster.
4. On `ssh-project-pw`, `StartForward` serves `marker.txt` through the local
   port; after `StopForward` the port no longer answers.
5. A 50 MiB upload and download keep the SHA-256 (also checked inside the
   container), and a repeated download never replaces the local file.
6. After removing the project (its master exits) and `rekey`, the probe fails
   with `ChangedHostKey` and `TrustHostKey` is refused.
7. `SshWorktreeAdd` refuses a branch `-f`, then adds a sibling worktree in
   `/workspace`; `WorktreeSummary` on the new entry reports its branch and
   start commit, and host Git lists it (run after step 3).

Masters, the daemon, the containers, their volumes and temporary keys are
removed on success and failure.

`cargo xtask gui ssh-hostkey` (after the test-support build) starts the same
fixture, opens an SSH project with an empty known-hosts file, clicks "Trust and
connect" in the host-key dialog (`ssh-hostkey-trust`), and captures the listed
project to `target/validation/native/ssh-hostkey.png`. It skips the same way
without Docker. Password sign-in in a terminal and `~/.ssh/config` aliases with
`ProxyJump` remain manual checks.
