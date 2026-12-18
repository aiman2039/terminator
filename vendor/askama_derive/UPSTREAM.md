Source: https://crates.io/crates/askama_derive/0.13.1 (MIT or Apache-2.0).

UniFFI uses Askama to generate Swift bindings. The manifest maps the
existing parser name to the maintained toml crate for RUSTSEC-2026-0374.
Only from_str is used. Remove this patch when upstream replaces basic-toml.

`src/input.rs` marks the unused upstream `ResultIter` helper `expect(dead_code)` so a
path-patched build stays warning-free.
