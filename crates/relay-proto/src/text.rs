//! Visible-text cleaning shared by the daemon and the phone. Format and
//! line/paragraph separator characters can hide or reverse visible text, so
//! they are always removed from names, replies and permission summaries.

use unicode_general_category::{GeneralCategory, get_general_category};

/// True for `Cf` format characters (BiDi controls included) and Unicode
/// line/paragraph separators. `char::is_control` covers only `Cc`.
#[must_use]
pub fn is_invisible(c: char) -> bool {
    matches!(
        get_general_category(c),
        GeneralCategory::Format
            | GeneralCategory::LineSeparator
            | GeneralCategory::ParagraphSeparator
    )
}

/// Removes control and invisible characters without replacing them.
#[must_use]
pub fn remove_control_and_invisible(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control() && !is_invisible(*c))
        .collect()
}

/// One visible line: control characters become spaces, invisible format and
/// separator characters are removed, and at most `max` chars are kept.
/// Returns the text and whether visible characters were cut.
#[must_use]
pub fn one_line(text: &str, max: usize) -> (String, bool) {
    let mut out = String::new();
    let mut count = 0usize;
    let mut truncated = false;
    for c in text.chars() {
        if is_invisible(c) {
            continue;
        }
        let c = if c.is_control() { ' ' } else { c };
        if count >= max {
            truncated = true;
            break;
        }
        out.push(c);
        count = count.saturating_add(1);
    }
    (out.trim().to_owned(), truncated)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_and_bidi_characters_are_removed_and_cutting_is_reported() {
        let hidden = "ls\u{202e} -la\u{2066}\u{200f}";
        assert_eq!(one_line(hidden, 64), ("ls -la".to_owned(), false));
        let (text, cut) = one_line("abcdef\nghi", 6);
        assert_eq!((text.as_str(), cut), ("abcdef", true));
        assert_eq!(
            remove_control_and_invisible("a\u{202a}b\u{2028}c\x1b"),
            "abc"
        );
    }
}
