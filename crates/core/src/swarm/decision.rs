//! Read-only parser for the recommendation and answer options of an owner
//! decision or a blocked task's question.
//!
//! `escalate_decision` writes `"<question>\n\nRecommendation: <rec>"` as the
//! decision brief; workers block with `"<question + recommendation>"` on one
//! line. Options have no fixed format, so common forms are accepted:
//! `Options: A | B | C` (also `;`, ` or `, or commas), an `Options:` line
//! followed by bullet or numbered lines, and `Option A: …` lines. Anything
//! else leaves the fields empty.

/// Most options returned for one decision.
pub const MAX_OPTIONS: usize = 6;
/// Most characters kept for one option or the recommendation.
pub const MAX_HINT_CHARS: usize = 300;

/// Recommendation and options found in decision text.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DecisionHints {
    pub recommendation: Option<String>,
    pub options: Vec<String>,
}

const REC_MARKERS: [&str; 4] = [
    "recommendation:",
    "recommended:",
    "recommend:",
    "suggestion:",
];
const OPTION_MARKERS: [&str; 3] = ["options:", "choices:", "alternatives:"];

/// Parses each text in order; the first recommendation and the first option
/// list found win.
#[must_use]
pub fn parse_decision(texts: &[&str]) -> DecisionHints {
    let mut hints = DecisionHints::default();
    for text in texts {
        let found = parse_one(text);
        if hints.recommendation.is_none() {
            hints.recommendation = found.recommendation;
        }
        if hints.options.is_empty() {
            hints.options = found.options;
        }
    }
    hints
}

fn parse_one(text: &str) -> DecisionHints {
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let mut hints = DecisionHints::default();
    let mut index = 0;
    while index < lines.len() {
        let line = lines.get(index).copied().unwrap_or_default();
        let lower = line.to_ascii_lowercase();
        if hints.recommendation.is_none()
            && let Some(rest) = after_marker(line, &lower, &REC_MARKERS)
        {
            let rest = cut_at_marker(rest, &OPTION_MARKERS);
            let rec = if rest.is_empty() {
                next_text_line(&lines, index)
            } else {
                Some(rest)
            };
            hints.recommendation = rec.and_then(clean_hint);
        }
        if hints.options.is_empty() {
            if let Some(rest) = after_marker(line, &lower, &OPTION_MARKERS) {
                let rest = cut_at_marker(rest, &REC_MARKERS);
                hints.options = if rest.is_empty() {
                    bullet_block(&lines, index.saturating_add(1))
                } else {
                    split_inline(rest)
                };
            } else if is_option_line(&lower) {
                hints.options = option_lines(&lines, index);
            }
        }
        index = index.saturating_add(1);
    }
    if hints.options.len() < 2 {
        hints.options.clear();
    }
    hints
}

/// The text after the first marker found in `line` (ASCII case-insensitive).
fn after_marker<'a>(line: &'a str, lower: &str, markers: &[&str]) -> Option<&'a str> {
    markers
        .iter()
        .filter_map(|m| lower.find(m).map(|at| at.saturating_add(m.len())))
        .min()
        .and_then(|end| line.get(end..))
        .map(str::trim)
}

/// `text` up to the first of `markers`, trimmed of trailing separators.
fn cut_at_marker<'a>(text: &'a str, markers: &[&str]) -> &'a str {
    let lower = text.to_ascii_lowercase();
    let end = markers
        .iter()
        .filter_map(|m| lower.find(m))
        .min()
        .unwrap_or(text.len());
    text.get(..end)
        .unwrap_or(text)
        .trim()
        .trim_end_matches(['.', ';', ',', '-', '('])
        .trim()
}

fn next_text_line<'a>(lines: &[&'a str], index: usize) -> Option<&'a str> {
    lines
        .iter()
        .skip(index.saturating_add(1))
        .find(|l| !l.is_empty())
        .map(|l| strip_bullet(l).unwrap_or(l))
}

fn split_inline(rest: &str) -> Vec<String> {
    let parts: Vec<&str> = if rest.contains('|') {
        rest.split('|').collect()
    } else if rest.contains(';') {
        rest.split(';').collect()
    } else if rest.contains(" or ") {
        rest.split(" or ").collect()
    } else {
        rest.split(',').collect()
    };
    collect_options(
        parts
            .into_iter()
            .map(|p| strip_bullet(p.trim()).unwrap_or(p)),
    )
}

/// Bullet or numbered lines starting at `start`, stopping at the first other line.
fn bullet_block(lines: &[&str], start: usize) -> Vec<String> {
    let items = lines
        .iter()
        .skip(start)
        .skip_while(|l| l.is_empty())
        .map_while(|l| strip_bullet(l));
    collect_options(items)
}

fn is_option_line(lower: &str) -> bool {
    lower.strip_prefix("option ").is_some_and(|rest| {
        let mut chars = rest.chars();
        chars.next().is_some_and(|c| c.is_ascii_alphanumeric())
            && matches!(chars.next(), Some(':' | ')' | '.'))
    })
}

/// Consecutive `Option A: …` lines starting at `start`.
fn option_lines(lines: &[&str], start: usize) -> Vec<String> {
    let items = lines
        .iter()
        .skip(start)
        .take_while(|l| is_option_line(&l.to_ascii_lowercase()))
        .filter_map(|l| l.get("option x:".len()..));
    collect_options(items)
}

/// The text after a `-`, `*`, `•`, `1.`, `1)`, `a)` or `(a)` prefix.
fn strip_bullet(line: &str) -> Option<&str> {
    let line = line.trim();
    if let Some(rest) = ["- ", "* ", "• ", "– "]
        .iter()
        .find_map(|p| line.strip_prefix(p))
    {
        return Some(rest.trim());
    }
    let inner = line.strip_prefix('(').unwrap_or(line);
    let label_len = inner
        .chars()
        .take_while(char::is_ascii_alphanumeric)
        .map(char::len_utf8)
        .sum::<usize>();
    let label_ok = (1..=2).contains(&label_len)
        && inner
            .get(..label_len)
            .is_some_and(|l| l.chars().all(|c| c.is_ascii_digit()) || l.len() == 1);
    let rest = inner.get(label_len..)?;
    let rest = rest
        .strip_prefix(". ")
        .or_else(|| rest.strip_prefix(") "))
        .or_else(|| rest.strip_prefix(": "))?;
    label_ok.then(|| rest.trim())
}

fn collect_options<'a>(items: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for item in items {
        let Some(clean) = clean_hint(item) else {
            continue;
        };
        if !out.iter().any(|o| o.eq_ignore_ascii_case(&clean)) {
            out.push(clean);
        }
        if out.len() >= MAX_OPTIONS {
            break;
        }
    }
    out
}

fn clean_hint(text: &str) -> Option<String> {
    let trimmed = text.trim().trim_end_matches(['.', ';', ',']).trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(trimmed.chars().take(MAX_HINT_CHARS).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn escalated_brief_yields_recommendation() {
        let hints = parse_decision(&["Deploy today?", "Deploy today?\n\nRecommendation: Yes"]);
        assert_eq!(hints.recommendation.as_deref(), Some("Yes"));
        assert_eq!(hints.options.len(), 0);
    }

    #[test]
    fn one_line_worker_question_with_inline_options() {
        let hints = parse_decision(&[
            "Which limit? Options: 100 rpm | 500 rpm | none. Recommendation: 100 rpm",
        ]);
        assert_eq!(hints.recommendation.as_deref(), Some("100 rpm"));
        assert_eq!(hints.options, opts(&["100 rpm", "500 rpm", "none"]));
    }

    #[test]
    fn bullet_and_option_lines() {
        let bullets =
            parse_decision(&["Pick a DB.\nOptions:\n- Postgres\n- SQLite\n\nRecommended: SQLite"]);
        assert_eq!(bullets.options, opts(&["Postgres", "SQLite"]));
        assert_eq!(bullets.recommendation.as_deref(), Some("SQLite"));

        let numbered = parse_decision(&["Choices:\n1. Ship now\n2) Wait a day\nThanks"]);
        assert_eq!(numbered.options, opts(&["Ship now", "Wait a day"]));

        let lettered = parse_decision(&["Option A: rewrite\nOption B: patch\nOption C: skip"]);
        assert_eq!(lettered.options, opts(&["rewrite", "patch", "skip"]));

        let or_form = parse_decision(&["Options: merge or rebase"]);
        assert_eq!(or_form.options, opts(&["merge", "rebase"]));
    }

    #[test]
    fn free_text_and_single_options_stay_empty() {
        assert_eq!(
            parse_decision(&["Should we ship?"]),
            DecisionHints::default()
        );
        assert_eq!(parse_decision(&["Options: only this"]).options.len(), 0);
        let next_line = parse_decision(&["Recommendation:\n- Keep v1"]);
        assert_eq!(next_line.recommendation.as_deref(), Some("Keep v1"));
        let many = parse_decision(&["Options: a, b, c, d, e, f, g, h, a"]);
        assert_eq!(many.options.len(), MAX_OPTIONS);
    }
}
