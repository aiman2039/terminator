# Phone relay (iPhone app over a Cloudflare relay)

Status: design, in progress. Replaces the loopback phone page (`remote-reply-v1`)
once it works end to end. Capability: `remote-relay-v1`.

## Parts

| Part | Where | Language |
|---|---|---|
| Protocol core | `crates/relay-proto` | Rust (UniFFI for iOS behind feature `uniffi`) |
| Relay | `relay/` | TypeScript Cloudflare Worker + one Durable Object class `Room` |
| Daemon client | `crates/daemon/src/relay/` | Rust |
| Desktop pairing UI | Settings → Notifications → Phone | Rust/egui |
| App | `ios/` | SwiftUI, iOS 17+ |

The daemon is the only authority. The relay checks signatures the daemon made and
passes opaque bytes; it never sees plaintext and never stores message content.

Managed enterprise policy and the relay dialer (OS, HTTP CONNECT proxy or command)
are described in [`ENTERPRISE_DEPLOYMENT.md`](ENTERPRISE_DEPLOYMENT.md). The threat
model is in [`THREAT_MODEL.md`](THREAT_MODEL.md).

## Keys

- **Daemon identity**: P-256 ECDSA key, `$data/relay-identity.key` (0600), made on first
  use. `room_id = base64url(SHA-256(daemon_pub_sec1_compressed)[0..16])` (22 chars).
  Nobody can squat a room: only the holder of that key can create or own it.
- **Device identity**: P-256 ECDSA key in the iPhone Secure Enclave, access control
  `.privateKeyUsage | .biometryCurrentSet`: every signature needs Face ID.
  `device_id = base64url(SHA-256(device_pub_sec1_compressed)[0..16])`.
- **Push key**: 32 random bytes per device, made by the daemon at pairing, sent inside
  the encrypted channel, kept in the app's shared keychain group (for the notification
  service extension).

All signatures are ECDSA P-256 SHA-256, DER-free fixed 64-byte `r||s`. All binary values in
JSON are base64url without padding.

## Relay wire (WebSocket `wss://RELAY/v1/rooms/ROOM_ID/ws`)

Text frames are JSON control frames; binary frames carry data.

1. Relay → client: `{"t":"challenge","nonce":B64(32)}`.
2. Client → relay, one of:
   - `{"t":"hello","role":"daemon","pub":B64,"sig":SIG(ctx("auth",room_id,nonce))}`.
     First daemon hello for a room creates it; `room_id` must equal the hash of `pub`.
   - `{"t":"hello","role":"device","pub":B64,"sig":SIG(ctx("auth",room_id,nonce))}`.
     `pub` must be in the room's current signed device list.
   - `{"t":"hello","role":"pairing","token":B64(32)}`. `SHA-256(token)` must equal the
     open pairing slot's `token_hash`, before `expires_ms`. Single use.
3. Relay → client: `{"t":"ok","peer_online":bool}` or `{"t":"error","code":"…"}` then close.
   Codes: `bad_sig`, `unknown_device`, `no_room`, `pairing_closed`, `rate_limited`,
   `too_large`, `bad_frame`.

`ctx(label, room_id, bytes) = "terminator-relay/v1/" + label + 0x00 + room_id + 0x00 + bytes`.

Daemon-only control frames (signed, so a relay breach cannot forge them):

- `{"t":"devices","list":B64(JSON),"sig":SIG(ctx("devices",room_id,list_bytes))}`, where
  the list JSON is `{"version":N,"devices":[{"id":…,"pub":…,"name":…}]}`. The relay keeps
  only a strictly higher `version`, and closes sockets of removed devices at once.
- `{"t":"pairing","slot":B64(JSON),"sig":…ctx("pairing",…)}`, slot JSON
  `{"version":N,"token_hash":B64,"expires_ms":N}`; `expires_ms` at most 10 minutes ahead.
  `version` grows for every signed opening and closing frame and the relay rejects a
  version not above the last one. Once a version has been seen for a room, an
  unversioned frame is rejected as `bad_frame` (older unversioned rooms stay compatible
  until their first versioned frame). A slot `{}` or `{"version":N}`
  closes pairing and closes open pairing sockets. Outbound push frames share the
  60-per-10-s control budget: pushes stop at 45, queue one newest notice per device,
  and device-list/pairing/close frames use the reserved headroom.
- `{"t":"push","req":B64(JSON),"sig":…ctx("push",…)}`, req JSON
  `{"device":ID,"apns_token":HEX,"payload":B64,"seq":N,"collapse":ID?}`. `collapse` =
  base64url(HMAC-SHA256(push key, "collapse" || thread)[..16]): opaque to the relay and
  Apple; the relay accepts `[A-Za-z0-9_-]{1,64}` (else `bad_frame`) and sends it as
  `apns-collapse-id`, so a newer push for the same task replaces the older one. The relay sends APNs with
  `mutable-content: 1` and body `{"aps":{"alert":{"title":"Terminator","body":"New notice"},"mutable-content":1},"c":PAYLOAD}`.
  `payload` at most 3 KiB. A failed push answers
  `{"t":"error","code":"push_failed","seq":N,"status":S}` with only a coarse `S`: `0` (no
  APNs key or APNs unreachable), `400` (APNs refused) or `500` (APNs error); the APNs
  reason is not passed on, so the relay is no device-token oracle. Pushes are budgeted
  at 600 per room per hour and 5000 per daemon IP key per UTC day; past that the relay
  answers `push_failed` with `"status":429,"reason":"rate_limited"` and sends nothing.

Binary data frames: `kind (1 byte) || peer (16 bytes) || body`.
- `kind 1`: data. From the daemon, `peer` is the target device or pairing session;
  from a device, the relay sets `peer` to the sender's id before it forwards to the daemon.
- `kind 2`: peer state, body `0` offline / `1` online (relay → client only).
A pairing connection gets a random 16-byte session id as its `peer`.
Max frame 64 KiB. If the target is offline the relay answers `kind 2` offline; nothing
is queued. The daemon's peer id, as devices see it, is 16 zero bytes.

Close codes: `4000` another socket of the same key replaced this one (reconnect on next
foreground); `4001` the device was revoked (the app stops and shows "This iPhone was
removed"). When a new device socket replaces an old one, the relay tells the daemon that
the old peer went offline before it sends the new peer online; the daemon drops the stale
Noise session on either signal.

Limits in the relay: connections must carry a valid `CF-Connecting-IP` (missing or
invalid is HTTP 400). IPv4 is counted exactly; IPv6 is counted by `/64` prefix (and
IPv4-mapped IPv6 as its IPv4 address). 20 new sockets per IP key per minute; per 10 s, the daemon socket may
send 2400 data frames and 16 MiB, a device socket 600 data frames and 2 MiB, and the
daemon 60 control frames (an older relay with 60 data frames per 10 s answers
`rate_limited`; the app then shows "Update your relay"); 10 rooms created per IP key per day; wrong pairing tokens never close the slot but are
limited to 10 per IP key per minute (then `rate_limited`). A room keeps at most 32
sockets that have not sent a hello (30 s deadline), at most 4 per IP key (a 5th is HTTP
429); past 32, a new socket closes the oldest pending one (`bad_frame`, close 1008)
instead of being refused. Rooms with
no hello for 30 days are deleted by a Durable Object alarm. WebSocket hibernation is
required; heartbeat is `setWebSocketAutoResponse("ping","pong")`. No timers.


## Daemon generations

All generations share the daemon identity, device list and room. Only the
catalog active generation holds the relay socket; a draining generation closes
its socket and keeps its local endpoint. The active generation is the relay
gateway for every live generation: it aggregates notices and `hosts_info`, and
routes notice operations, terminal and chat streams and typed keys to the
generation that owns the notice, session or stream. Stream ids are shared
across generations. A phone keeps one computer and one pairing across updates
and can use sessions owned by a draining generation until they end.

## Session (end to end, inside data frames)

`Noise_NN_25519_ChaChaPoly_SHA256` with `snow`, prologue `ctx("noise",room_id,"")`.
Phone is the initiator. Each side authenticates by signing the handshake hash `h`:

- message 1 (phone → daemon): `e`. Payload empty.
- message 2 (daemon → phone): Noise `e, ee` with an empty payload (48 bytes), followed
  by the first transport message `{"pub":…,"sig":SIG(ctx("bind",room_id,h))}` over the
  final `h`, signed with the daemon identity key. (A signature inside the Noise payload
  of message 2 cannot cover the final `h`, so a relay could swap the ephemeral key.)
  The phone checks `pub` against the pinned daemon key (from the QR code fingerprint at
  pairing, saved after) and that `room_id` is the hash of `pub`.
- message 3 (phone → daemon, transport): `{"pub":…,"sig":SIG(ctx("bind",room_id,h))}` with
  the device key (Face ID). Daemon checks `pub` is a paired device (or, while pairing,
  continues with the pairing steps below).

After that, application messages are JSON, one per transport message:

Phone → daemon: `{"id":N,"op":"list"}`, `{"id":N,"op":"ping"}`,
`{"id":N,"op":"peek","notice":ID}`,
`{"id":N,"op":"reply","notice":ID,"state":STATE,"text":"…"}`,
`{"id":N,"op":"dismiss","notice":ID}`, `{"id":N,"op":"snooze","notice":ID,"minutes":15}`,
`{"id":N,"op":"apns","token":HEX}`,
`{"id":N,"op":"allow","notice":ID,"event_seq":N,"auth":SIG}`, `{"id":N,"op":"deny","notice":ID,"event_seq":N,"auth":SIG}`.
Daemon → phone: `{"id":N,"ok":true,…}` / `{"id":N,"ok":false,"error":"stale"|"…"}`, and
unsolicited `{"op":"notices","items":[…],"capabilities":["permission-reply-v2","relay-ping-v1"]}`
when notices change. The `list` response carries the same `capabilities`.
`peek` (a screen snapshot) carries at least the notice text, so it answers
`unsupported` unless notice text is on (the computer switch and not
`disable_notice_text`); the loopback phone page answers 403 the same way.
`ping` is the lightweight heartbeat: it answers `{"id":N,"ok":true}` with no
items and is advertised as `relay-ping-v1`. The app sends it through the Noise
session every 10 s with an 8 s timeout; an older daemon without the capability
gets `list` instead, whose answer also refreshes the notices. One timeout is a
miss and the next answer clears it; two misses in a row close the session so
the connect loop reconnects. Only a real timeout ends the session as
`RPCError.timeout`; relay and channel errors (`revoked`, `replaced`, `relay`)
stay as they are.

Notice item: `{"id":…,"agent":…,"project":…,"project_id":…?,"state":"waiting_permission","created_ms":N,
"text":…?,"permission":{"tool":"Bash","summary":"cargo test","event_seq":N}?}`.
`permission` is present only when the phone may answer now; `tool` and `summary` come
only from the agent's hook input (tool name and a short line of the tool input), never
from terminal text. `session` and `project_id` are present only with terminal access on.

### Allow and deny (`permission-reply-v2`)

The phone shows Allow once / Deny only when the daemon sent `permission-reply-v2` and
the item has `permission`; the old unsigned `permission-reply-v1` is not advertised.
`auth` is `base64url(SIG(ctx("permission", room_id, h || notice 0 || event_seq u64 BE || allow))))`
made with a fresh device-key Face ID key, bound to the Noise session hash `h`, the
room, the notice, the hook event and the choice. A missing or wrong signature,
or a notice from no current paired device, is refused as `auth` with nothing typed.
`permission.truncated` warns that the summary was cut at 160 chars (or the tool name at
64 chars); Allow on such a prompt is refused as `truncated`, while Deny stays available.
The daemon answers with one key per agent: `claude` and `codex`
allow `1`, deny ESC. It never sends Enter, `2`, or an "always" key. Another agent gets
`unsupported_agent` and nothing is typed. The key is sent only when all hold:

- the notice is the newest open WaitingPermission notice of its agent run, from a hook;
- exactly one prompt is open for that run (`PermissionRequest` opens one, keyed by a hash
  of the tool name and input made in the hook helper; `PostToolUse`/`PostToolUseFailure`
  with the same key closes it; `Stop`, `StopFailure`, `UserPromptSubmit`, `Interrupt`,
  `SessionEnd` close all);
- `event_seq` is that prompt's event and no counted hook event of the run came after it
  (Claude Code's late `permission_prompt` notification does not count and opens nothing);
- no client input reached the PTY after the event (GUI, ctl, phone reply, broadcast;
  terminal query replies do not count), because a local Esc fires no hook;
- no phone answered this notice before.

Else the answer is `stale` and nothing is typed. A queued answer gets its final `ok` or
`stale` response after the writer checks and writes the key; the check runs under the
PTY writer lock, the session commit lock and the device authorization lock. A blocked
write stalls only that session and device, not other hooks or authorization changes.
After the key, the daemon resolves the notice (a deny fires no hook) and adds
"Answered from iPhone NAME: Allow once|Deny" to its details. A spooled `PermissionRequest` (see `docs/INTEGRATIONS.md`) older than 60 s never
offers Allow. Prompt state is memory only.

Rules kept from the phone page: allowlist only; reply is one line, at most 2 KiB, control
characters removed, typed without Enter; reply is bound to notice id and state (stale →
error, nothing typed); a WaitingPermission notice refuses a text reply (only Allow and Deny
can answer it); notice text only with the opt-in; no attach, spawn, shutdown, Enter.
Allow and deny send only the fixed keys above.

### Terminal and chat (`remote-terminal-v1`)

Off by default. Two opt-ins, both checked by the daemon on every operation (never by the
relay): Settings → iPhone "Allow terminal access" (`Options::terminal`) on that computer,
and the device scope in `relay-devices.json` (`notices` by default, `view`, `control`).
The daemon lists `remote-terminal-v1`, `remote-terminal-reflow-v1` and
`remote-project-add-v1` in `capabilities` only while the switch is on.
Without the switch or with a too low scope the answer is `forbidden`.

Binary transport messages: a plaintext that starts with `{` is JSON. `0x01` is terminal
output (daemon → phone): `0x01 || stream u32 || off u64 || flags u8 || bytes` (at most
32 KiB; flags `1` snapshot start, `2` snapshot end, `4` resync). `0x02` is typed keys
(phone → daemon, Full control only): `0x02 || stream u32 || seq u32 || bytes` (1 to
4096 bytes; `seq` grows by one per frame; the app coalesces keys for 30 ms). Big endian.

Phone → daemon (JSON, `id` as above):

- `hosts_info` (View): `{"hosts":{"projects":[{id,name,remote,missing}],"sessions":[{id,project,
  label,kind:"shell"|"editor"|"agent",agent?,agent_state?,live,rows,cols,
  desktop_attached,chat,controller?,activity?,updated_at?}],"scope":"view",done_today?}}`. No VNC.
  `activity` is one sanitized line (at most 160 chars): the agent's current step (newest
  notice summary or OSC 7501 message). Only View or Full control devices get it, and only
  while notice text is allowed (`include_text`, cleared by `disable_notice_text`); it never
  carries screen content (that needs a signed `term_open`). `updated_at` is the unix second of the last output or agent
  change. `done_today` counts agent turns completed since local midnight (in memory only).
- `term_open {session, mode:"view"|"control", take?, auth, open_ctr}` →
  `{"opened":{stream,resume,mode,rows,cols,size_owner}}`, then a snapshot (`0x01` frames
  from `SNAPSHOT_START` to `SNAPSHOT_END`) and live output. `auth` is
  `base64url(SIG(ctx("term",room_id, h || "term" 0 session 0 mode 0 || open_ctr u64 BE)))`
  made with the device key (a fresh signature per open; the phone's one Face ID
  approval, asked on the first connect after the app comes to the foreground, covers
  connects, opens, review reads and swarm writes until the app is backgrounded;
  permission answers still ask each time); `open_ctr` must be greater than
  every earlier one in this Noise session. Editors are view only. A second `control`
  open of a controlled session answers `busy` unless `take:true`; then the earlier
  phone gets `term_mode {stream, mode:"view"}`.
- `resume {stream, resume, last_off}` after a reconnect (120 s, same device, no Face ID):
  replays from `last_off` when the daemon still has it, else a resync snapshot. It never
  raises the mode; a lowered scope ends the stream.
- `term_ack {stream, off}` at least every 64 KiB or 250 ms; the daemon sends at most
  256 KiB ahead of the last ack. The replay buffer keeps at most this window and drops
  its oldest frames; a resume from a dropped offset gets a resync snapshot. `term_pause`
  / `term_unpause` (a hidden screen; unpause resyncs, unpause on a live stream is
  ignored; at most 10 toggles per second) and `term_close`.
- `term_resize {stream, rows, cols}` (Full control, `remote-terminal-reflow-v1`): reflows
  the PTY to the phone even while a desktop pane is attached. The daemon saves the
  desktop size once, reports `size_owner: "phone"`, and restores the desktop size when
  the stream pauses, ends, the phone disconnects or the relay socket closes. The phone
  gets `term_size` on each change. Older daemons without the capability refuse while a
  desktop pane is attached with `size_owned`.
- `term_paste {stream, text}` (Full control, at most 64 KiB): control characters other
  than line ends and tab and the end-of-paste marker are removed, bracketed when the
  program asked for it, never an added Enter. The app asks before a multi-line paste.
- `term_create {project}` (Full control): a new local shell; `ok`, then
  `{"op":"term_created","request":ID,"session"|"error":…}`.
- `project_add {path}` (`remote-project-add-v1`, Full control): adds an existing local
  folder as a project. `path` must be an absolute folder path on the computer, at most
  4096 bytes with no control characters. The daemon canonicalizes the folder and adds
  it like New project on the desktop; a non-folder or missing folder answers `failed`
  with a `message`. `ok` means the project was added (or the existing project was
  selected again). Rate limit: 5 per device and 10 per daemon per minute. The audit log
  records `project_add` without the path.
- `chat_open {session, auth, open_ctr}` (`auth` with `kind` "chat", mode "view") →
  `{"opened":{stream,resume,agent}}` then `chat_turns`. Only for a session whose newest
  hook report carries a Claude Code or Codex conversation id; else `no_chat`.
  `chat_close {chat}`.
- `chat_send {chat, text, submit, state}` (Full control, at most 16 KiB): typed through
  the Ask agent paste path; Enter only with `submit`. Refused as `stale` (nothing typed)
  unless the agent is still in `state`; `submit` also needs `waiting_input` or
  `completed`.

Daemon → phone: `term_size {stream,rows,cols,size_owner}`, `term_mode {stream,mode}`,
`term_end {stream,reason}` (`exited`, `revoked`, `scope`, `desktop_stop`, `closed`,
`gone`), `chat_turns {chat, turns:[{index, role:"user"|"assistant"|"thinking"|"tool"|
"diff"|"notice", text?, tool?:{name,summary,input_preview,result_preview?,error}, path?,
unified?}], first, agent_state?}` (replace turns by `index`; text cut to 16 KiB, tool
previews to 4 KiB), `chat_end {chat,reason}`, `term_created`. Notice items carry
`session` while the switch is on.

Limits per device: 4 streams and chats, 10 opens per minute, 50 input frames per second
per stream, 256 KiB of paste per minute, 5 new terminals per minute (10 per daemon), at
most 2 pending new terminals (4 per daemon) in an 8-entry queue; 8 streams per daemon,
of which a device below Full control may fill only 6 (2 stay for Full control). Review
jobs: 8 queued or running per daemon, at most 4 of them from one device.
Error codes: `forbidden`, `auth`, `busy`, `limit`, `size_owned`, `no_chat`, `not_found`,
`invalid`.

### Project review (`remote-review-v1`)

Read-only review with the same two opt-ins as terminal access: the computer switch
(Settings → iPhone app → Allow terminal access) and a device scope of View or higher.
It never writes files, the index, refs or Git state and never reads PTY text. Local
projects run read-only Git with `GIT_OPTIONAL_LOCKS=0`, hooks off, external
diff/textconv off, a 10 s timeout and bounded output; paths after `--`, commits through
`rev-parse --verify`, and request paths/query/hash validated at decode. SSH projects
answer `unsupported` in v1.

Phone → daemon JSON operations:

- `review_summary {project}` → `{"kind":"summary","summary":{project,name,remote,branch,head?,base?,unstaged,staged,branch_changes,chips:[{kind,number?,title,url,state?}]}}`.
  Chips include a PR/MR only with Settings → Fetch PR metadata on, and issue
  references (`#N`) from the last 20 commit subjects.
- `review_changes {project,scope:"unstaged"|"staged"|"branch"}` → `{"kind":"changes",scope,changes:[{path,status,added?,deleted?}],truncated}`.
- `review_diff {project,path,scope}` → `{"kind":"diff",path,scope,unified,truncated,binary,added,deleted}`.
- `review_tree {project,path}` → `{"kind":"tree",path,entries:[{name,path,directory,bytes?}],truncated}`.
- `review_search {project,query}` → `{"kind":"search",query,paths,truncated}` (file paths only).
- `review_preview {project,path,rev?}` → `{"kind":"preview",preview:{path,text,binary,truncated,bytes,base64?,media_type?,rev?}}`.
  `rev` (a full 40/64 lowercase hex hash, checked at decode) reads the file at that commit:
  `rev-parse --verify --end-of-options <rev>^{commit}`, `ls-tree --end-of-options <rev> -- <path>`
  (regular files only) and `cat-file blob <oid>`, with the same path, ignore, private and
  size rules (non-image blobs over 1 MiB are refused). The answer repeats `rev`; an older
  daemon omits it and the app shows "Showing the current version".
  Small images (at most 24 KiB) come as base64; other binary files have empty text.
- `review_history {project,path}` → `{"kind":"history",path,commits:[{hash,short,author,date,subject}],truncated}`.
- `review_blame {project,path}` → `{"kind":"blame",path,lines:[{line,hash,short,author,date,summary,text,uncommitted}],truncated}`.
- `review_commit {project,hash}` → `{"kind":"commit",commit:{hash,short,author,email,date,subject,message,files,unified,truncated,chips}}`.

The response field is `review` with `ok:true`. A failed review request has
`ok:false, error:"failed"|"invalid"|"not_found"|"forbidden"|"unsupported"|"limit"` and an
optional `message` for display. Answers are bounded for one relay data frame: text, diff,
blame and commit text at most 24 KiB, 300 file rows, 100 search matches, 50 history
entries, 600 blame lines and 100 commit files. Control characters in text fields are
replaced with spaces. Result rows whose path is empty, longer than 512 characters, has a
control character or a `.git` component are dropped instead of cut, and `truncated` is
set. The serialized answer is trimmed until it fits one frame (with `truncated` set). A
preview or diff request accepts a project-relative path or an absolute path inside the
project folder; `.git` paths are refused. Review never lists or reads Git-ignored paths
(checked with `git check-ignore --no-index`; a Git error, timeout or limit fails closed),
including tracked files that match `.gitignore`, or hidden and key-like paths
(dot-prefixed components, `*.pem`, `*.key`, `id_rsa*`, `credentials*`, `secrets*`):
tree, search, changes, diff, history, blame and preview omit or refuse them. Commit views
filter both the file list and the diff to allowed public paths before Git receives the
pathspec. Every review Git call passes `--literal-pathspecs`, so a path such as
`:(top).env` cannot expand pathspec magic. Preview and untracked diff open the parent
directory without following a symlink and open regular files with `O_NOFOLLOW`,
`O_NONBLOCK` and bounded deadline-aware reads; a filesystem race that swaps an ancestor
directory is still possible for another local process and is documented as a residual
limit. Blame runs with `--no-textconv`, so a repository textconv driver cannot run
commands. PR chips call `gh` or `glab` only for exact `github.com` or `gitlab.com`
origin hosts, and accept only `https://` URLs on that remote host; remote URL credentials
are rejected for chips.

`review_diff`, `review_tree`, `review_preview`, `review_history`, `review_blame` and
`review_commit` also require a device-key signature (`auth`, `open_ctr`) like
`term_open` and `chat_open`: OpenAuth kind `"review"`, session = project id, mode
`"view"`, bound to the Noise handshake hash and a growing session counter kept per
`(peer, handshake hash)` so a reconnect starts again at 1 (the map holds at most 64
sessions). The app asks Face ID once when a review session starts and reuses that
unlocked key for later reads while the app is in the foreground. The daemon advertises
`remote-review-auth-v1`; a missing, wrong or replayed signature gets `auth`. Older
clients without a signature are refused for these reads;
`review_summary`, `review_changes` and `review_search` keep the View scope check only.

Review operations run on a small worker pool, not on the relay worker thread, and never
hold the terminal hub mutex while they run or check access. One review operation has an
8 s overall deadline and uses the remaining time for each Git or CLI call. Access (the
current relay and terminal switches and the device scope) is checked before rate
admission, and the worker checks the current switches and scope again before it runs.
Policy refusals (access, rate or queue limit, and an older generation) are written to
`relay-audit.log` (`refused` with the error code); ordinary review errors such as a
missing project or a failed Git call are not. `review_cancel {request}` cancels a queued
job or marks a running job to stop at the next Git/CLI call; its key is the device peer,
the Noise handshake hash and the request id, so a reconnect cannot hit an older job. The
app sends it only for canceled review Tasks, never for terminal, chat or notice calls.
Turning off the computer switch or the relay cancels every queued and running review job
of every live generation. Revoking a paired device or changing its scope sends a
per-device cancel to every live generation. Cancellations send a failure response for the
canceled request, including server-side cancels. Each device may submit 60 review
operations per minute, and the queue holds at most 8 jobs. The gateway routes a review
operation (including `HasProject`) to the live generation that owns the project, so a
draining generation can answer; that generation runs the review on its own worker and
waits for it, and the cancel frame reaches that worker. Review gateway calls wait longer
than the 8 s review deadline, and a cancel that arrives before its target job is
remembered so the late job cancels at once. An older generation that cannot answer
`HasProject` gets `unsupported`. `terminator://file`, `path:line` and `file://` links
route to native review; loopback http(s) never opens Safari on the phone.

The daemon taps output with a bounded 1 MiB buffer that never blocks the PTY reader;
an overflow drops the buffer and sends a resync snapshot. It flushes a stream when 16 KiB
wait or the oldest byte is 50 ms old (200 ms when the phone sent no key for 2 s), and at
once after a phone key. `relay-audit.log` (0600, 1 MiB, two files) records opens, closes,
takes, creates, scope changes, stops, revokes and refusals, and the byte count of a chat
send, never typed or chat text.

Typed keys, pastes, chat sends, notice replies and permission keys go to a per-session
writer thread (256 queued writes), never from the relay worker. Before each PTY write the
writer checks the device, its scope, the stream lifetime and pause state, the agent state
and the desktop Stop epoch; a queued write does not run after revoke, a scope drop, a
stream pause or close, or Stop. A queued permission key is bound to its prompt and run;
a queued reply is bound to its notice; a failed queue or a cancelled permission reservation
restores the prompt. A chat send is written only if the agent state is still
the one the phone saw, checked before the text and before Enter. A queued `term_create`
rechecks device scope, the computer switch, the project and Stop before it runs. The desktop shows
"iPhone attached (N)" in the header with Stop, and a PHONE chip on each pane an iPhone
shows. The desktop keyboard always works.

### Agent Swarm (`remote-swarm-v1`)

View or Full control, with the computer's terminal-access switch on. `swarm_list`,
`swarm_snapshot`, `swarm_read`; Full control adds `swarm_decide`, `swarm_post`,
`swarm_unblock` and `swarm_stop`. With `remote-swarm-auth-v1` every write carries
`auth` and `open_ctr`: a fresh Face ID open signature (as for `term_open`) with `kind`
the operation name, `session` the target, mode `control` and a counter that grows within
the Noise session. The target is `board/task#HEX` with `HEX` the lowercase hex SHA-256 of
the UTF-8 answer or comment (`board/task` for an unblock without answer, `board` for
stop), so a signature never covers other text. A missing, bad or reused
signature answers `auth` and changes nothing; older phones without it are refused. Board summaries carry `total`; a snapshot carries `revision` (the newest
task `updated_at`) and `truncated?` when tasks were left out from the end so the reply
fits one relay frame. Tasks carry a sanitized one-line `activity` (at most 160 chars, the
latest non-system thread message), and blocked tasks `recommendation` and `options`
parsed from "Recommendation:" / "Options:" forms (`crates/core/src/swarm/decision.rs`).
Approve and option buttons send that text through the unchanged `swarm_decide`.
`swarm_changes {board,since}` returns `{board,status,revision,total,tasks,truncated?}`
with tasks whose `updated_at > since` (newest 128, fewer when the reply would not fit one
frame; `truncated` then). The app polls it every 4 s with
`since = revision - 1` and uses `swarm_snapshot` when it is refused (`invalid` on older
daemons) or `truncated`.

## Pairing

1. Desktop: Pair iPhone. Daemon makes secret `S` (32 bytes), `token = HMAC-SHA256(S,"token")`,
   sends the signed pairing slot, shows the QR code:
   `terminator://pair?r=RELAY_URL&room=ROOM_ID&s=B64(S)&fp=B64(SHA-256(daemon_pub))`.
2. Phone scans, makes its Secure Enclave key, connects with `role:"pairing"`, runs the
   Noise handshake, checks the daemon `pub` against `fp`.
3. Phone message 3 payload adds `"name":DEVICE_NAME,"mac":HMAC(S, ctx("pair",room_id,h))`.
   The `mac` binds the session to the QR secret: a relay in the middle cannot pass it.
4. Phone shows `sas = (u32 from SHA-256(ctx("sas",room_id,h))[0..4]) mod 1_000_000`, 6 digits.
5. Desktop shows "Approve iPhone NAME?" with a code field. The user types the code shown on
   the phone; only a matching code and an explicit Approve adds the device: daemon sends a
   new signed device list, closes the pairing slot, sends the push key to the phone. Cancel
   or 10 minutes closes the slot.

Revoke on the desktop sends a new device list without that device.

## Push

The daemon encrypts each alert for a device with ChaCha20-Poly1305, key = push key, nonce
= 4 zero bytes || `seq` (u64 big endian), AAD = `ctx("push",room_id,device_id)`.
Plaintext JSON `{"title":…,"body":…,"notice":ID?,"kind":…?,"thread":…?,"board":…?,"task":…?,"session":…?,"badge":N?}`;
`body` is present only with the notice-text opt-in. `kind` is `needs_you`,
`worker_blocked`, `turn_finished` or `swarm_finished`; `thread` groups alerts
(`session:<id>`, `board:<id>/task:<key>`, …); `badge` is the needs-you count. The
extension sets the thread identifier and badge; a tap routes by ids only. With terminal
access on, the daemon also pushes (to View/Full control devices) once per board scan when
swarm tasks start waiting and once when a board ends. A scan (every 10 s) reads the 64 most
recently written boards with a 100 ms busy timeout; a board it cannot read keeps its
previous state. What was pushed is kept in `relay-swarm-pushes.json`; a push still queued
(no budget, or the relay socket closed) is not recorded, so it is sent after a reconnect
or restart. A swarm `body` is one line without control or BiDi characters, at most 1 KiB,
and is left out when the sealed push would not fit. Notifications have no Allow/Deny actions: an answer needs
Face ID over a live session. Push `c` = base64url(`seq` u64 BE || ciphertext || tag); `seq` starts at 1.
In notice items, `created_ms: 0` means "no time". The app's
notification service extension decrypts and replaces the alert, and rejects a `seq` it saw.
It never shows the relay's own alert text: on any failure or timeout it shows a local
"Terminator" / "New notice" alert carrying only a paired `r`.
When the notice-text opt-in is on, the decrypted `body` replaces the generic alert body,
so iOS can show it on the lock screen and in notification previews. The APNs body also
carries `"r": ROOM_ID` (not secret: the relay knows it), so an app paired with more than
one computer picks that computer's push key and `seq` record.
APNs key (`.p8`), key id, team id and topic are Worker secrets.

## End-to-end test without an iPhone

`cargo xtask phone-e2e` (after `npm ci` in `relay/` and a workspace build) runs
`wrangler dev --local` on `127.0.0.1` with fresh state and no APNs secrets, an
isolated debug daemon and a software phone made with `relay-proto` (an
in-memory P-256 key in place of the Secure Enclave). Only for this, a debug
daemon with `TERMINATOR_RELAY_DEV_LOOPBACK=1` accepts the relay URL
`ws://127.0.0.1:PORT` and connects without TLS; release builds never read the
variable and accept only `wss://`. The phone reads the QR link itself because
`PairingUrl::parse` accepts only `https`/`wss` relays.

## Upgrade notes

- **Pairing version rollback.** The relay stores the newest pairing `version` per
  room as soon as it sees a versioned pairing frame. An older daemon that is rolled
  back after that point sends unversioned pairing frames and receives `bad_frame`
  in that room, so it cannot open or close pairing slots there. Existing paired
  devices and the relay socket still work; upgrade the daemon again (or let the
  room expire) before pairing in that room. Rooms that never saw a versioned
  frame keep accepting unversioned pairing frames from older daemons.

## Placeholders until the end

Relay URL default, Apple team id, bundle id (`com.example.terminator`), APNs key: all are
config values with placeholders. Nothing is hard-coded to a real account.
