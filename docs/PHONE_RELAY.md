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
  `{"token_hash":B64,"expires_ms":N}`; `expires_ms` at most 10 minutes ahead. An empty
  slot `{}` closes pairing.
- `{"t":"push","req":B64(JSON),"sig":…ctx("push",…)}`, req JSON
  `{"device":ID,"apns_token":HEX,"payload":B64,"seq":N}`. The relay sends APNs with
  `mutable-content: 1` and body `{"aps":{"alert":{"title":"Terminator","body":"New notice"},"mutable-content":1},"c":PAYLOAD}`.
  `payload` at most 3 KiB.

Binary data frames: `kind (1 byte) || peer (16 bytes) || body`.
- `kind 1`: data. From the daemon, `peer` is the target device or pairing session;
  from a device, the relay sets `peer` to the sender's id before it forwards to the daemon.
- `kind 2`: peer state, body `0` offline / `1` online (relay → client only).
A pairing connection gets a random 16-byte session id as its `peer`.
Max frame 64 KiB. If the target is offline the relay answers `kind 2` offline; nothing
is queued. The daemon's peer id, as devices see it, is 16 zero bytes.

Close codes: `4000` another socket of the same key replaced this one (reconnect on next
foreground); `4001` the device was revoked (the app stops and shows "This iPhone was
removed").

Limits in the relay: 20 new sockets per IP per minute, 60 data frames per socket per
10 s, 10 rooms created per IP per day, pairing tokens tried 5 times per slot. Rooms with
no hello for 30 days are deleted by a Durable Object alarm. WebSocket hibernation is
required; heartbeat is `setWebSocketAutoResponse("ping","pong")`. No timers.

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

Phone → daemon: `{"id":N,"op":"list"}`, `{"id":N,"op":"peek","notice":ID}`,
`{"id":N,"op":"reply","notice":ID,"state":STATE,"text":"…"}`,
`{"id":N,"op":"dismiss","notice":ID}`, `{"id":N,"op":"snooze","notice":ID,"minutes":15}`,
`{"id":N,"op":"apns","token":HEX}`,
`{"id":N,"op":"allow","notice":ID,"event_seq":N}`, `{"id":N,"op":"deny","notice":ID,"event_seq":N}`.
Daemon → phone: `{"id":N,"ok":true,…}` / `{"id":N,"ok":false,"error":"stale"|"…"}`, and
unsolicited `{"op":"notices","items":[…],"capabilities":["permission-reply-v1"]}` when
notices change. The `list` response carries the same `capabilities`.

Notice item: `{"id":…,"agent":…,"project":…,"state":"waiting_permission","created_ms":N,
"text":…?,"permission":{"tool":"Bash","summary":"cargo test","event_seq":N}?}`.
`permission` is present only when the phone may answer now; `tool` and `summary` come
only from the agent's hook input (tool name and a short line of the tool input), never
from terminal text.

### Allow and deny (`permission-reply-v1`)

The phone shows Allow once / Deny only when the daemon sent the capability and the
item has `permission`. The daemon answers with one key per agent: `claude` and `codex`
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

Else the answer is `stale` and nothing is typed. After the key, the daemon resolves the
notice (a deny fires no hook) and adds "Answered from iPhone NAME: Allow once|Deny" to its
details. A spooled `PermissionRequest` (see `docs/INTEGRATIONS.md`) older than 60 s never
offers Allow. Prompt state is memory only.

Rules kept from the phone page: allowlist only; reply is one line, at most 2 KiB, control
characters removed, typed without Enter; reply is bound to notice id and state (stale →
error, nothing typed); notice text only with the opt-in; no attach, spawn, shutdown, Enter.
Allow and deny send only the fixed keys above.

## Pairing

1. Desktop: Pair iPhone. Daemon makes secret `S` (32 bytes), `token = HMAC-SHA256(S,"token")`,
   sends the signed pairing slot, shows the QR code:
   `terminator://pair?r=RELAY_URL&room=ROOM_ID&s=B64(S)&fp=B64(SHA-256(daemon_pub))`.
2. Phone scans, makes its Secure Enclave key, connects with `role:"pairing"`, runs the
   Noise handshake, checks the daemon `pub` against `fp`.
3. Phone message 3 payload adds `"name":DEVICE_NAME,"mac":HMAC(S, ctx("pair",room_id,h))`.
   The `mac` binds the session to the QR secret: a relay in the middle cannot pass it.
4. Both show `sas = (u32 from SHA-256(ctx("sas",room_id,h))[0..4]) mod 1_000_000`, 6 digits.
5. Desktop shows "Approve iPhone NAME? Code 123456". Only an explicit Approve adds the
   device: daemon sends a new signed device list, closes the pairing slot, sends the push
   key to the phone. Cancel or 10 minutes closes the slot.

Revoke on the desktop sends a new device list without that device.

## Push

The daemon encrypts each alert for a device with ChaCha20-Poly1305, key = push key, nonce
= 4 zero bytes || `seq` (u64 big endian), AAD = `ctx("push",room_id,device_id)`.
Plaintext JSON `{"title":…,"body":…,"notice":ID}`; `body` is present only with the
notice-text opt-in. Push `c` = base64url(`seq` u64 BE || ciphertext || tag); `seq` starts at 1.
In notice items, `created_ms: 0` means "no time". The app's
notification service extension decrypts and replaces the alert, and rejects a `seq` it saw.
APNs key (`.p8`), key id, team id and topic are Worker secrets.

## Placeholders until the end

Relay URL default, Apple team id, bundle id (`com.example.terminator`), APNs key: all are
config values with placeholders. Nothing is hard-coded to a real account.
