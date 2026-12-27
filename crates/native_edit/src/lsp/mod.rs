//! I/O-free LSP stdio core: framing, message types, request builders,
//! response parsers, UTF-16 position math, and the server command table.
//!
//! Spawning servers, owning pipes, and polling belong to the host (the
//! app manager): this module never creates processes, threads, or
//! sockets, so the crate stays standalone-publishable. The one exception
//! is [`find_server`], which stats candidate paths while probing `PATH`
//! — a pure lookup with no protocol or daemon coupling.
//!
//! Outgoing messages are built with `serde_json` (full control over the
//! minimal capability set); incoming payloads deserialize through
//! `lsp-types` and convert into the small native structs below, so the
//! view never depends on protocol types.
use std::path::{Path, PathBuf};

use serde_json::Value;
use url::Url;

mod completion;
mod custom;
mod edits;
mod hierarchy;
mod navigate;
mod parsing;
mod requests;
mod server;
mod servers;
mod types;
mod wire;

pub use completion::*;
pub use custom::{
    CUSTOM_PREFIX, CustomServer, custom_families, custom_languages, parse_custom_servers,
    set_custom_servers, store_custom_servers,
};
pub use editor::indent::FormatOptions;
pub use editor::snippet::*;
pub use edits::*;
pub use hierarchy::*;
pub use navigate::*;
pub use parsing::*;
pub use requests::*;
pub use server::*;
pub use servers::*;
pub use types::*;
pub use wire::*;

#[cfg(test)]
mod completion_tests;
#[cfg(test)]
mod tests;
