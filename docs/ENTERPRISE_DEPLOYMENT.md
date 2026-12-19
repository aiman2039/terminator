# Enterprise deployment notes

This page is for IT administrators who deploy Terminator to managed computers and iPhones.

## No VPN required

Terminator needs no bundled VPN or Tailscale. The desktop daemon makes one outbound `wss://` connection to the configured relay. Traffic to the relay uses the normal OS network path. If your organization requires a corporate proxy or a private network, enforce it in one of these ways:

1. **OS or MDM proxy.** Set the system proxy or VPN on the Mac, Linux host or iPhone. TLS validation and relay URL validation stay on.
2. **HTTP CONNECT proxy for the relay only.** Set `[dialer] mode = "proxy"` in the managed policy file, or set `TERMINATOR_RELAY_DIALER=proxy` and `TERMINATOR_RELAY_PROXY=http://HOST:PORT`. Credentials are not allowed in the proxy URL. Use a transparent proxy or a command dialer when credentials are needed.
3. **Command dialer.** Set `[dialer] mode = "command"` with an absolute executable path. The daemon starts the command with only `HOST PORT` in argv (no secrets) and bridges its stdin/stdout to the relay. The command must do its own authentication, for example with a tunnel client and its own credential store.

A bad dialer value fails closed. The daemon never falls back to the direct OS dialer. Connect time is bounded; the default timeout is 10 seconds and the valid range is 1–120 seconds (policy `timeout_seconds` 0 means the default).

## Managed policy (desktop)

Place one strict TOML file at the platform path:

| Platform | Path |
|---|---|
| macOS | `/Library/Application Support/Terminator/policy.toml` |
| Linux | `/etc/terminator/policy.toml` |
| Windows | `%ProgramData%\Terminator\policy.toml` |

`TERMINATOR_POLICY_FILE` overrides the path. When this variable is set, a missing file also fails closed. On Unix, the policy file must be a regular file owned by root (`uid 0`) with no group or other write bits (`chmod 0644`); its parent folder must also be a root-owned directory with no group or other write bits. The file is opened with `O_NOFOLLOW` and its attributes are read from the open descriptor to prevent replacement races. On Windows, the file and its parent folder must be owned by Administrators or SYSTEM and their DACLs must grant no write access to other principals. Symlinks, broken symlinks, reparse points, non-regular files, wrong ownership and group/other writable files or folders fail closed. The dialer command from a managed policy must be a regular file with the same ownership and write rules, and its parent folder must also be root/Administrators-owned and not group or other writable. Unix opens it with `O_NOFOLLOW` and checks the open descriptor; Linux executes that checked descriptor. Windows checks the open handle DACL, rejects reparse points and holds a read-only share while spawning so the file cannot be replaced. A policy with a managed URL, allow list or deny rule refuses the debug loopback URL unless that rule explicitly permits it. The daemon and GUI cache the parsed policy and refresh it from file metadata at most once per second; opening Settings refreshes it off the paint path.

Example:

```toml
version = 1
disable_phone_page = true
disable_terminal = false
disable_notice_text = true
terminal_control_minutes = 30   # Full control drops to View after 30 min; 0 = no expiry

[relay]
disabled = false
require_managed = true
managed_url = "wss://relay.corp.example"
allow_hosts = ["relay.corp.example"]
deny_hosts = []
allow_urls = []
deny_urls = []

[dialer]
mode = "os"          # os | proxy | command
proxy = ""           # http://HOST:PORT when mode = "proxy"
command = ""         # absolute path when mode = "command"
timeout_seconds = 10
```

Rules:

- `version` must be `1`.
- Unknown keys or bad values fail closed.
- `relay.disabled` turns the relay connection off.
- `relay.managed_url` pins the relay URL and stops user edits.
- `relay.require_managed` needs `managed_url`.
- `allow_hosts` / `allow_urls` restrict which relay a user may select when no managed URL is pinned.
- `deny_hosts` / `deny_urls` always refuse a relay host or URL.
- `disable_phone_page` stops the loopback phone page.
- `disable_terminal` stops iPhone terminal and chat access, and refuses scope changes above Notices.
- `disable_notice_text` removes notice text from the iPhone app, pushes, ntfy, and the phone page.
- `terminal_control_minutes` (0–1440) limits how long a Full control scope lasts. After the time, Full control drops to View. 0 keeps the scope until you change it.
- Settings shows "Managed by your organization" and the effective policy. Edits that policy forbids are refused by the GUI and the daemon.

When no policy file exists, shipping defaults do not change.

## Managed policy (iPhone)

Use MDM to deliver the Managed App Configuration dictionary (`com.apple.configuration.managed`) for the app bundle. The dictionary values use the same schema as the desktop file (a single `TerminatorManagedPolicy` key containing the dictionary or JSON is also accepted). Top-level app-writable UserDefaults keys are ignored. A non-dictionary or invalid managed configuration fails closed. Example managed configuration:

```json
{
  "version": 1,
  "relay": {
    "require_managed": true,
    "managed_url": "wss://relay.corp.example",
    "allow_hosts": ["relay.corp.example"]
  },
  "disable_terminal": false,
  "disable_notice_text": false
}
```

The app rejects unknown keys and bad values and fails closed: it blocks relay connections, pairing, terminal access and notice text. Settings shows "Managed by your organization" and the effective policy. Pairing links with a refused relay host fail before connecting. Relay URL and host matching is canonical: case, trailing slashes, default ports and trailing host dots do not bypass allow or deny rules.

`terminal_control_minutes` is enforced by the computer: it clamps existing Full control devices when policy loads or changes, rejects control operations after expiry and ends open control streams. For strict enforcement set the key in the computer policy. The iPhone also enforces a local full-control expiry timer when the key is in its MDM policy (the timer starts when the app first observes Full control) and lists the expiry in Settings. The app publishes its managed notice-text decision, an explicit unmanaged marker and a publish time to the shared keychain group. The notification service extension reads its own MDM policy from UserDefaults where the MDM profile delivers it to the extension bundle: that direct policy decides immediately and must agree with the shared snapshot. When the extension cannot see MDM policy directly, any snapshot (managed or explicit unmanaged) is accepted only for five minutes after the app last published it. An MDM change made while the app is closed takes effect at once if the extension receives the MDM policy directly, otherwise within five minutes; after that, notice text in pushes fails closed until the app opens. Unmanaged installs are subject to the same five-minute freshness rule for notice text in pushes when the extension cannot see policy; in-app notice text is unchanged. While the app is foreground it republishes the snapshot every two and a half minutes so pushes keep notice text. If publishing fails, Settings shows a warning; the old snapshot is deleted, or a fail-closed snapshot is written if deletion cannot be confirmed. The local Full control timer starts only while a nonzero limit is active and restarts when the app restarts; the computer policy is authoritative. The app watches UserDefaults notifications for the policy key, app activation and a ten-second foreground check; unchanged policy does no keychain write, and changes close streams and clear notice text promptly.

## Metadata visibility

The relay operator can see connection metadata: IP addresses, times, room ids, device ids, online state, frame sizes and APNs delivery requests. The relay passes end-to-end encrypted payloads and cannot read notices, terminal output, typed keys, replies or chat text. See [`THREAT_MODEL.md`](THREAT_MODEL.md).

## Keys and data

| Item | Where | Notes |
|---|---|---|
| Daemon identity key | `$data/relay-identity.key` on the computer | 0600; room id is derived from it |
| Paired devices and scopes | `$data/relay-devices.json` on the computer | 0600; no private keys of devices |
| Device key | iPhone Secure Enclave | Face ID for each connection and each open |
| Push key | App keychain group | Used by the notification service extension |
| Audit log | `$data/relay-audit.log` | 0600, rotated; no typed or chat text |
| Phone page device tokens | `$data/remote-reply-devices.json` (0600) | Hashed tokens only |

Never copy keys between computers. To remove a phone, use Revoke in Settings. To replace a computer key, re-pair the phones.

## Supply chain

Generate and check CycloneDX 1.5 SBOMs with:

```sh
cargo xtask sbom
# or: sh scripts/check.sh sbom
```

The Security workflow uploads the SBOM files as an artifact. Install `cargo-cyclonedx` once with `cargo install cargo-cyclonedx --locked`.

## Vulnerability reporting

Use GitHub private vulnerability reporting. See [`SECURITY.md`](../SECURITY.md).
