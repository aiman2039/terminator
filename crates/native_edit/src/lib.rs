//! Native editing host: vim engine and buffer come from the `editor` crate,
//! syntax highlighting from `highlight`. This crate keeps the egui view,
//! LSP protocol, folding, row layout, highlight cache and the remaining
//! native-editor pieces.

#![forbid(unsafe_code)]

pub mod blocks;
pub mod clipboard;
pub use editor::{cells, doc, indent, vim};
pub mod finder;
pub mod fold;
pub mod highlight;
pub mod inlay;
pub mod lsp;
mod row_edits;
mod rows;
pub mod spacers;
pub mod treesitter;
pub mod view;
