//! Highlight cache and row layout per buffer. Pure highlighting lives in
//! the `highlight` crate; this module re-exports its API and keeps the
//! revision-keyed cache shared by a buffer's views.

pub use ::highlight::{
    Language, MAX_HIGHLIGHT_BYTES, SYNC_HIGHLIGHT_BYTES, Span, SpanStyle, highlight_text,
    language_for_path, syntax_for_path, syntax_set, theme,
};

mod cache;
pub use cache::{EnsureInput, HighlightCache};

#[cfg(test)]
mod tests;
