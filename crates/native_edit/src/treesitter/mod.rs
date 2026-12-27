//! Outline from the syntax tree, for when no language server answers.
//! Tree-sitter highlighting lives in the `highlight` crate.

mod outline;
#[cfg(test)]
mod tests;

pub use outline::{has_outline, outline};
