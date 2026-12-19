# Formal verification

Small, executable checks for the security-critical state machines. They run
as normal Rust tests; the TLA+ model checks the same rules over a bounded
abstract state space.

## Permission gate (`permission-reply-v1`)

- `PermissionGate.tla` + `PermissionGate.cfg` model the daemon's gate rules:
  one fresh open prompt, no conflict, no PTY input after the prompt, one
  answer per notice, no Allow for a truncated summary, and rollback.
  TLC checks `TypeOK` and `Safe` over `Keys = {k1, k2}`, `Requests = {r1, r2}`,
  `Notice = n1`, `MaxTick = 4`.
  Run: `java -jar tla2tools.jar -config PermissionGate.cfg PermissionGate.tla`
  (the jar is the TLA+ tools release `tla2tools.jar`).
- `crates/daemon/src/relay/gate_properties.rs` checks the real `Gate` impl:
  proptest event sequences against the same invariants, an exhaustive
  bounded model check over short event sequences, duplicate/conflict rules,
  terminal-state clearing and the fixed key map.
- `crates/daemon/src/relay/tests/permission.rs` keeps the end-to-end fixture
  tests.

## Relay protocol and pairing

- `crates/relay-proto/tests/formal.rs` (proptest) checks signed control
  frames verify only for their key, room, frame kind and bytes; pairing slot
  expiry and token binding; PairingUrl round-trip; MAC binding to room and
  handshake; `ctx` domain separation; hello nonce binding; device list
  validation.

## Untrusted input and graph rules

- `crates/plugins/src/zip_path_properties.rs` checks zip entry paths:
  accepted paths stay under the destination; absolute, parent, backslash,
  NUL and drive-like names are refused.
- `crates/core/src/flow/graph_properties.rs` checks flow graph checking and
  run order: accepted DAGs get a permutation respecting every `needs` edge
  and longest-chain depth; duplicate IDs, unknown needs and cycles are
  refused.

Crypto primitives (P-256, HMAC, Noise) are library code; these checks cover
the repository's protocol rules around them, not the primitives.
