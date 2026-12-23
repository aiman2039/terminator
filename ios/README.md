# Terminator Remote (iPhone)

SwiftUI app (iOS 17+, iPhone only) for the phone relay in `docs/PHONE_RELAY.md`:
pair by QR code, see Agents inbox notices, peek a screen, reply (typed without Enter),
dismiss, snooze, and encrypted push alerts.

## Build

1. `brew install xcodegen`
2. `rustup target add aarch64-apple-ios aarch64-apple-ios-sim`, then `cargo xtask ios-core`.
   It writes `ios/RelayCoreGenerated/` (UniFFI Swift file, C header and module map; needs
   only the Command Line Tools) and `ios/RelayCore.xcframework` (needs Xcode). Both are
   build output and are not committed.
3. `cd ios && xcodegen`
4. Open `ios/TerminatorRemote.xcodeproj` in Xcode, pick your iPhone, Run.
   SwiftTerm 1.21.0 has a build tool plugin; Xcode asks once to trust it.
   For command-line builds, run `scripts/ios-trust-plugins.sh` first: it
   installs only the pinned SwiftTerm plugin fingerprint from
   `ios/trusted-plugins.json` into SwiftPM's security store, so package
   plugin validation stays on. Update that fingerprint when SwiftTerm moves.
   The build and release scripts and the iOS workflow run it automatically.

Face ID, the Secure Enclave and push need a real iPhone; the simulator cannot pair.

Or use the repository scripts: `scripts/build-ios.sh` builds for the simulator (unsigned, no account), and `scripts/release-ios.sh` archives and uploads to TestFlight (`--build N` sets the build number, `--export-only` writes the `.ipa`). The Release workflow's `ios-testflight` job does the upload for stable tags when `vars.IOS_TESTFLIGHT` is `true`; see `scripts/README.md`.

TestFlight needs the App Store Connect app record, a Production APNs key in the relay (`APNS_SANDBOX = "0"`), `aps-environment: production`, and an Apple ID in Xcode or an App Store Connect API key plus an Apple Distribution `.p12` (`IOS_DISTRIBUTION_P12` and `IOS_DISTRIBUTION_PASSWORD`) in CI.

## Values to fill in

| Value | Where | Placeholder |
|---|---|---|
| Bundle id | `project.yml` → `settings.base.APP_BUNDLE_ID` | `com.cyberdyne.terminator` |
| Team id | `project.yml` → `settings.base.DEVELOPMENT_TEAM` | `9ZX3LU246A` |
| Push environment | `project.yml` → `aps-environment` (`development` or `production`) | `production` (TestFlight); use `development` with `APNS_SANDBOX = "1"` in `relay/wrangler.toml` for an Xcode device build |

Derived from the bundle id (no edit needed; `scripts/ios-provision.py` registers missing ones without capabilities, so enable any capability they need in the Apple Developer portal):

- Extension bundle ids: `<bundle id>.notifications` (notification service) and
  `<bundle id>.widgets` (Lock Screen progress Live Activity; no capabilities)
- Keychain groups: `<team id>.<bundle id>` (app only) and `<team id>.<bundle id>.shared`
  (app and extension; holds the push key)
- Capabilities on the app id: Push Notifications. Keychain Sharing is not a portal toggle;
  Xcode automatic signing applies the `keychain-access-groups` entitlement.

The relay URL is not in the app: it comes from the pairing QR code. The APNs key (`.p8`),
key id, team id and topic (= bundle id) are Worker secrets of the relay.

## Layout

- `Shared/`: code for the app and the notification extension (base64url, contexts,
  push decryption, keychain).
- `TerminatorRemote/Core/`: UI-free logic (wire frames, pairing link, SAS, reply rules,
  WebSocket, Noise boundary, connection loop).
- `TerminatorRemote/Core/RelaySession.swift`: the boundary to the Rust core.
  `RelayCoreAdapter.swift` is the only file that uses the UniFFI bindings.
- `TerminatorRemote/Core/HostStore.swift`, `HostClient.swift`, `HostsModel.swift`: one
  pairing, Secure Enclave key, push key and connection per computer (keychain
  `pairing.<roomId>`, push `push.<roomId>`; an old single pairing moves on first start).
  The notification extension picks the computer by the push body's `r`.
- `Shared/ComputerName.swift`: the name the user gives a computer (after pairing, or
  Rename in Settings). It stays on this iPhone, in the shared keychain group
  (`name.<roomId>`), so the extension shows it on an alert. Forget removes it.
- `TerminatorRemote/Core/HostsModel+Taps.swift`, `UI/TapScreen.swift`: a notification tap
  waits for the unlock, closes what is open, then opens its notice or session. While the
  computer connects it shows "Opening the notice…" with Cancel.
- `TerminatorRemote/Core/TermWire.swift`, `TerminalStream.swift`, `ChatStore.swift`,
  `TerminalModel.swift`: terminal and chat streams (`remote-terminal-v1`). Each open
  signs a fresh Face ID signature over `h` and a growing `open_ctr`.
- `TerminatorRemote/Core/ChatDraft.swift`: the chat draft and reading place of a session,
  in memory only. A successful send or Forget clears the draft.
- `TerminatorRemote/Core/PermissionDetails.swift`, `UI/PermissionDetailsView.swift`: the
  full request of a permission prompt (`permission-details-v1`, up to 8 KiB). The screen
  asks for it when it opens and shows every field as plain text with line numbers. Allow
  once turns on after the end was on the screen, and signs the shown value
  (`signShownPermission`). The text is only in memory: it is cleared when the screen
  closes, the app goes to the background or the request changes. Without the capability
  the summary rule stays.
- `TerminatorRemote/Core/ReviewModels.swift`, `HostClient+Review.swift`, `DiffParser.swift`:
  read-only project review (`remote-review-v1`): Changes, Files, Diff, History, Blame
  and commit views. The daemon enforces the computer switch and View scope.
- `TerminatorRemote/Core/LinkRouter.swift`, `LinkText.swift` and `UI/LinkHandling.swift`:
  typed `terminator://` routes (pair, session, notice, project, file), `path:line` and
  `file://` review links, loopback addresses that never open Safari, and the Trusted
  links confirmation sheet for other schemes. Settings manages trusted schemes.
- `TerminatorRemote/UI/ReviewProjectViews.swift`, `ReviewDiffViews.swift`,
  `ReviewFileViews.swift`: project Sessions | Changes | Files tabs, unified diff with
  folded context and a file pager, native file preview, history, blame and commit views;
  Ask agent pre-fills the composer and never sends.
- `TerminatorRemote/UI/`, `TerminatorRemote/App/`: SwiftUI and UIKit. `TerminalHost.swift`
  wraps SwiftTerm (Swift package, see `project.yml`).
- `TerminatorRemote/UI/NowView.swift`, `Core/NowModel.swift`: the Now tab (Working,
  Needs you, Done today; notices, waiting and working sessions, swarm boards). Sessions
  and boards are polled every 20 s while the app is active. Needs you has every waiting
  agent, one row per session (`notice.session` is an id only if `hosts_info` has it:
  older computers send a label); the tab badge and the app icon badge use the same count.
- `ProgressActivity/`, `TerminatorRemoteWidgets/`: the opt-in Lock Screen Live Activity
  (counts only). The app starts, updates and ends it; there is no ActivityKit push.
- `NotificationService/`: decrypts the `c` field of a push; anything wrong shows a local
  generic "New notice" (`Shared/PushFallback.swift`), never the relay's alert text.
- `Tests/`: Swift Testing unit tests for the UI-free logic.

## Deep links

`terminator://pair?…` pairs a computer. `terminator://session?room=&session=`,
`notice?room=&id=`, `project?room=&id=&tab=changes|files&path=&line=` and
`file?room=&project=&path=&line=&column=` switch to the computer first, then push the
screen. A missing computer or item shows a Link Not Available screen. A link never
allows or denies a permission prompt and never sends text. `http(s)` links use the
system browser; localhost/127.0.0.1/[::1]/0.0.0.0 never use Safari on the phone.
Other schemes ask first unless listed under Settings → Links → trusted schemes.
`terminator-mark:` shell-integration links are ignored.

## Checks without Xcode

The UI-free files compile and test against the macOS SDK:

```sh
swiftc -typecheck -swift-version 5 -target arm64-apple-macosx14.0 ios/Shared/*.swift ios/TerminatorRemote/Core/*.swift
```

To check `RelayCoreAdapter.swift` against the real bindings, run `cargo xtask ios-core`
first, then add `-I ios/RelayCoreGenerated/include ios/RelayCoreGenerated/*.swift` to the
command above (`xcrun --sdk macosx swiftc …` if plain `swiftc` finds no standard library).

For the tests, put `Shared/` and `Core/` in a SwiftPM target named `TerminatorRemote`
and `Tests/` in a test target, then run `swift test` (with the Command Line Tools only:
`swift test -Xswiftc -plugin-path -Xswiftc <toolchain>/usr/lib/swift/host/plugins/testing`).
`VectorTests` reads `crates/relay-proto/testdata/vectors.json` from the repository.

## Security stops

Only the relay can show a different computer key for a room (the room id is derived
from the pinned key), so these stop the connect loop until the next foreground or
retry, but never save a block or delete push secrets:

- The computer's key does not match the pinned key (`NoiseError.WrongDaemon`, or a saved
  room id that is not the start of the fingerprint): "Possible attack: the relay
  presented a different computer key."
- The relay closes with 4001 or answers `unknown_device`.

A block saved by an older version ("The computer's key changed", "This iPhone was
removed") still shows its screen; only Forget pairing leaves it.

Close 4000 (a newer socket of this iPhone took over) stops the loop until the next
foreground; it does not block the pairing.
