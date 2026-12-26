# Threat model

This page lists the main trust boundaries of Terminator and the remote phone features. It is a concise map, not a full security proof.

## Trust boundaries

| Part | Trusted by | Does not trust |
|---|---|---|
| Desktop GUI and daemon | The local user and the OS account | Terminal output, agent hooks, network peers |
| Phone relay (Cloudflare Worker + Durable Object) | No one for content | It only routes opaque bytes and checks daemon signatures |
| iPhone app | The paired daemon key (pinned from the QR code) | The relay, the network, other phones |
| Managed policy file | The OS administrator | Local user edits, user settings |

The daemon is the authority. The relay never sees plaintext. The GUI and daemon run as the same local user.

Local IPC sockets live in the mode-0700 runtime directory, bind as mode 0600 from creation, compare 256-bit auth and session tokens in constant time, and on Unix reject connections whose peer effective UID differs from the daemon's. Windows uses TCP loopback and relies on the private runtime directory and token, because TCP has no per-peer UID check. Same-user processes (including agents) can still reach local IPC when they can read the token file. The target generation of `Request::RelayGateway` intersects incoming options with its own local relay settings and managed policy, but `Request::RemoteRelay` Approve and Full control remain explicit desktop actions in the GUI and typed-code/CLI automation; a mandatory interactive gate would need a new protocol capability.

## Relay metadata

The relay can see:

- client IP addresses and connection times;
- the room id (`base64url(SHA-256(daemon public key)[0..16])`);
- the device ids in the signed device list and the online state of peers;
- frame sizes, timing and APNs delivery requests, with the APNs device token.

The relay cannot see:

- device names (daemons before this change sent them in the signed device list);
- notice text, terminal output, typed keys, chat text or reply text;
- the pairing secret, the daemon private key, the device private key or the push key;
- the per-device scope and the `relay-audit.log` content.

A room id is not a secret. A relay operator can learn that a room is active. Use a relay your organization trusts for availability and metadata policy. The default relay URL is `wss://terminator-relay.cyberdyne-systems.si`; a user can point it at their own relay.

Linux release-archive auto-update is opt-in and accepts only the exact GitHub release asset URL for the release tag after HTTPS; it verifies the tarball's SHA-256 against the `SHA256SUMS.txt` downloaded from the same release before extraction. The release archive is unsigned (no EdDSA signature like macOS Sparkle), so HTTPS and the GitHub release account remain the trust anchor; package-manager installs never self-update.

An outsider who knows a room id can hold only a few unauthenticated sockets in it: 4 per IPv4 address or IPv6 `/64` and 8 per IPv6 `/48`, and a full room closes sockets of the network that holds the most. Many separate networks together can still delay new connections to one room; open connections are not affected. Someone who already has a phone's APNs token can learn if it is still valid and can send it generic alerts, up to a budget per token. Using up that budget also delays real pushes to that phone.

## Pairing

Pairing needs three independent facts:

1. The QR code carries a random 32-byte secret, the room id and the daemon key fingerprint.
2. The phone proves the QR secret in the Noise session and shows a 6-digit code derived from the handshake hash.
3. The desktop user types that code and clicks Approve.

A relay in the middle cannot pass the QR secret check or the daemon signature check. The phone pins the daemon public key at pairing. The room id is derived from that key and the core checks both, so the real daemon can never present a different key for a room: a different key can only come from the relay running its own handshake. The phone then stops that connection with a "possible attack" warning, but does not persist a block or delete push secrets on this relay-only evidence (like close 4001 / `unknown_device`); blocks saved by older versions are still honoured until Forget pairing. Revoke removes a device at once and the relay closes its socket. Pairing slots expire after 10 minutes and are single use.

## Noise session and permissions

Every phone session uses `Noise_NN_25519_ChaChaPoly_SHA256`. Both sides sign the handshake hash with their P-256 identity keys. The phone key stays in the Secure Enclave and needs Face ID.

Allow and Deny (`permission-reply-v1`) are narrow:

- only a hook `PermissionRequest` opens a request; terminal text never opens one;
- the daemon sends one fixed key per agent (allow once or deny), never Enter and never an "always allow" key;
- the request must be the newest event, no local input came after it, and no earlier phone answer exists;
- no subagent of the same session has an open prompt, whose dialog could be the one on screen;
- a stale request types nothing.

## Terminal input

Terminal access is off by default and needs two opt-ins: the computer switch and a per-device scope (`Notices`, `View`, `Full control`). Every terminal or chat open needs a fresh device-key signature bound to the Noise session and a growing counter. The phone asks Face ID once per foreground session (first connect), reuses that approval for connects, opens, review reads and swarm writes, and drops it when the app goes to the background; permission answers still ask Face ID each time. After the background, a paired app stays covered by a lock screen until a new Face ID approval. Someone holding the unlocked phone with the app in the foreground can therefore open sessions without another prompt.

- View is read only.
- Full control adds typed keys, paste, new terminals, resize and chat send.
- Paste never adds Enter and needs confirmation for more than one line.
- Chat Send types without Enter; only Send and submit presses Enter, bound to the agent state the phone saw.
- Agent Swarm writes (decide, post, unblock, stop) need Full control and a fresh device-key signature (made with the foreground Face ID approval) bound to the Noise session, the operation, its target, a hash of the answer or comment text and a growing counter.
- Devices below Full control can fill only 6 of the 8 daemon stream slots and one device only half of the review queue, so another paired phone cannot lock Full control out.
- The relay never reads terminal output or typed keys. It only forwards end-to-end encrypted data frames.

A compromised iPhone with Full control can type into terminals of its paired computer. Revoke in Settings or Stop ends its streams at once. Scope changes end streams above the new scope. Managed policy can set `terminal_control_minutes` to make Full control expire to View.

## Push messages

Push payloads are encrypted with a per-device ChaCha20-Poly1305 key. The key is sent inside the encrypted pairing session and kept in the app keychain group. The notification service extension decrypts the payload and rejects a replayed `seq`. The `seq` is also the nonce: after a daemon start or a change of the device file by another writer it moves up to the clock, so a restored or copied data directory does not use one again. This does not cover a restore together with a clock set back, or a virtual machine whose memory is copied or restored while the daemon runs. The APNs body contains only a generic alert and the room id; notice text is in the encrypted payload and is sent only with the opt-in. The relay composes the APNs alert, so the extension never shows it: it builds the displayed content locally from the decrypted payload, or on any failure or timeout a fixed "Terminator" / "New notice" alert whose userInfo keeps only a paired room id (no notice id, so a tap opens the Inbox).

## Managed policy

A managed policy file is read from the OS path or `TERMINATOR_POLICY_FILE`. Unknown keys, bad values, symlinks, user-owned or group/other writable files, or an unreadable explicit file fail closed: relay, phone page, terminal access and notice text turn off. The daemon enforces the policy, and Settings refuses edits that policy forbids. URL and host rules use canonical comparison so case, trailing slashes, default ports and trailing dots cannot bypass them. The parser cache refreshes from file metadata at most once per second, and the GUI paint path reads only the in-memory cache.

On iPhone, MDM delivers the Managed App Configuration dictionary under `com.apple.configuration.managed`; top-level app-writable UserDefaults keys are ignored. The app parses the same schema with strict keys and fails closed on an invalid policy or non-dictionary configuration. Pairing and connection stop for refused relay URLs. Terminal and notice text are off when policy disables them. The app publishes the managed notice-text decision, an explicit unmanaged marker and a publish time into the shared keychain group. The notification service extension reads its own MDM policy where delivered to the extension bundle; that direct policy decides at once and must agree with the shared snapshot. When the extension cannot see MDM policy, every snapshot (managed or unmanaged) is accepted only for five minutes after publishing; missing, invalid, mismatched or stale snapshots fail closed. This leaves a residual window of up to five minutes for an MDM change while the app is closed if the MDM profile does not reach the extension bundle, and notice text in pushes fails closed after five minutes without a foreground app for unmanaged installs too. While foreground the app republishes every two and a half minutes and checks the policy key on UserDefaults notifications, activation and every ten seconds, closing streams the phone may no longer use and clearing loaded notice text. The app also enforces `terminal_control_minutes` locally when set on the phone (the timer restarts with the app), while the computer policy remains authoritative.

## Network and dialer

The daemon relay socket uses the OS TLS verifier and accepts only `wss://` relay URLs (plain `ws://127.0.0.1` only in a debug loopback build). An administrator may select an HTTP CONNECT proxy or a command dialer through policy or environment. A bad selection fails closed and never falls back to the OS dialer. No proxy credentials go in argv. The command dialer receives only the relay host and port in argv. A managed command dialer must be a trusted regular file in a trusted folder; Unix checks the opened descriptor and Linux executes it, while Windows checks the handle DACL and blocks replacement while spawning. Proxy DNS resolution and the CONNECT exchange share the total connect deadline. In a debug build with `TERMINATOR_RELAY_DEV_LOOPBACK=1`, the exact `ws://127.0.0.1:PORT` loopback form is allowed only when no managed or allow/deny rule refuses it; policy URL rules otherwise accept only `wss://`.

## Supply chain

- `Cargo.lock` is committed and release builds use it.
- CI runs `cargo audit`, `cargo deny`, OSV-Scanner and optional Snyk, Socket and OWASP scans.
- `cargo xtask sbom` (or `sh scripts/check.sh sbom`) generates CycloneDX 1.5 SBOMs for the workspace and checks them. The Security workflow uploads the SBOM files.
- Voice/audio models and release assets are pinned by checksum where applicable.
- Neovim and language servers are not bundled.

## Out of scope

- A compromised local OS account or administrator (can read the data directory, keys and policy file).
- A compromised relay that breaks availability (it can drop traffic; clients reconnect with backoff).
- Agents that run with the user's OS permissions.
- Pushing a malicious GitHub workflow or release secret leak; use repository controls.
- VPN or Tailscale deployment. Terminator does not bundle a VPN.
