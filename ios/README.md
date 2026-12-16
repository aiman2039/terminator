# Terminator Remote (iPhone)

SwiftUI app (iOS 17+, iPhone only) for the phone relay in `docs/PHONE_RELAY.md`:
pair by QR code, see Agents inbox notices, peek a screen, reply (typed without Enter),
dismiss, snooze, and encrypted push alerts.

## Build

1. `brew install xcodegen`
2. `cargo xtask ios-core` (builds `ios/Frameworks/RelayCore.xcframework` from `crates/relay-proto`)
3. `cd ios && xcodegen`
4. Open `ios/TerminatorRemote.xcodeproj` in Xcode, pick your iPhone, Run.

Face ID, the Secure Enclave and push need a real iPhone; the simulator cannot pair.

## Values to fill in

| Value | Where | Placeholder |
|---|---|---|
| Bundle id | `project.yml` → `settings.base.APP_BUNDLE_ID` | `com.example.terminator.remote` |
| Team id | `project.yml` → `settings.base.DEVELOPMENT_TEAM` | empty |
| Push environment | `project.yml` → `aps-environment` (`development` or `production`) | `development` |

Derived from the bundle id (no edit needed, but register them in the Apple Developer portal):

- Extension bundle id: `<bundle id>.notifications`
- Keychain groups: `<team id>.<bundle id>` (app only) and `<team id>.<bundle id>.shared`
  (app and extension; holds the push key)
- Capabilities on the app id: Push Notifications, Keychain Sharing.

The relay URL is not in the app: it comes from the pairing QR code. The APNs key (`.p8`),
key id, team id and topic (= bundle id) are Worker secrets of the relay.

## Layout

- `Shared/`: code for the app and the notification extension (base64url, contexts,
  push decryption, keychain).
- `TerminatorRemote/Core/`: UI-free logic (wire frames, pairing link, SAS, reply rules,
  WebSocket, Noise boundary, connection loop).
- `TerminatorRemote/Core/RelaySession.swift`: the boundary to the Rust core.
  `RelayCoreAdapter.swift` is the only file that uses the UniFFI bindings.
- `TerminatorRemote/UI/`, `TerminatorRemote/App/`: SwiftUI and UIKit.
- `NotificationService/`: decrypts the `c` field of a push; anything wrong shows the
  generic "New notice".
- `Tests/`: Swift Testing unit tests for the UI-free logic.

## Checks without Xcode

The UI-free files compile and test against the macOS SDK:

```sh
swiftc -typecheck -swift-version 5 -target arm64-apple-macosx14.0 ios/Shared/*.swift ios/TerminatorRemote/Core/*.swift
```

For the tests, put `Shared/` and `Core/` in a SwiftPM target named `TerminatorRemote`
and `Tests/` in a test target, then run `swift test`.
