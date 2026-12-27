use super::*;

#[test]
fn cache_only_recomputes_on_key_change() {
    let mut cache = HighlightCache::default();
    cache.ensure(EnsureInput {
        language: Language::Rust,
        dark: true,
        revision: 1,
        text: "fn a() {}".into(),
    });
    let first = cache.line(0).to_vec();
    assert_ne!(first.len(), 0);
    cache.ensure(EnsureInput {
        language: Language::Rust,
        dark: true,
        revision: 1,
        text: "fn replaced() {}".into(),
    });
    assert_eq!(cache.line(0), first.as_slice());
    cache.ensure(EnsureInput {
        language: Language::Rust,
        dark: true,
        revision: 2,
        text: "fn b() {}".into(),
    });
    assert_eq!(cache.line(0).len(), first.len());
    assert!(cache.is_current(Language::Rust, true, 2));
    assert!(!cache.is_current(Language::Rust, false, 2));
}

#[test]
fn a_large_buffer_highlights_on_a_worker_without_blocking_the_frame() {
    let ctx = egui::Context::default();
    let text = "fn a() { let x = 1; }\n".repeat(SYNC_HIGHLIGHT_BYTES / 20);
    assert!(text.len() > SYNC_HIGHLIGHT_BYTES);
    let mut cache = HighlightCache::default();
    let input = |revision| EnsureInput {
        language: Language::Rust,
        dark: true,
        revision,
        text: text.as_str().into(),
    };
    cache.ensure_async(input(1), &ctx);
    // The call returns before the parse: nothing is current yet.
    assert!(!cache.is_current(Language::Rust, true, 1));
    // While the worker runs (or once it landed) no new text is wanted.
    assert!(!cache.wants_text(Language::Rust, true, 1));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while !cache.is_current(Language::Rust, true, 1) {
        assert!(std::time::Instant::now() < deadline, "worker never landed");
        cache.wants_text(Language::Rust, true, 1);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_ne!(cache.line(0).len(), 0);
    // A newer revision wants text again and keeps the old spans painted.
    assert!(cache.wants_text(Language::Rust, true, 2));
    assert_ne!(cache.line(0).len(), 0);
}

#[test]
fn a_small_buffer_still_highlights_in_the_same_call() {
    let ctx = egui::Context::default();
    let mut cache = HighlightCache::default();
    cache.ensure_async(
        EnsureInput {
            language: Language::Rust,
            dark: true,
            revision: 1,
            text: "fn a() {}".into(),
        },
        &ctx,
    );
    assert!(cache.is_current(Language::Rust, true, 1));
    assert_ne!(cache.line(0).len(), 0);
}

#[test]
fn split_views_share_one_highlight_per_revision() {
    let mut first = HighlightCache::default();
    first.ensure(EnsureInput {
        language: Language::Rust,
        dark: true,
        revision: 7,
        text: "fn a() {}".into(),
    });
    let mut second = HighlightCache::default();
    second.share_spans(&first);
    assert!(second.is_current(Language::Rust, true, 7));
    assert_eq!(second.line(0), first.line(0));
}

#[test]
fn restored_folds_carry_into_a_forked_view_but_not_into_large_files() {
    let doc = crate::doc::Doc::new("fn a() {\n    x();\n}\n");
    let mut cache = HighlightCache::default();
    cache.restore_folds(&doc, Language::Rust, &[0]);
    assert_eq!(cache.folds().folded_starts(), [0]);
    assert_eq!(cache.fork_folds().folds().folded_starts(), [0]);
    // Large-file mode finds no regions, so nothing folds.
    let big = crate::doc::Doc::new(format!("fn a() {{\n{}}}\n", "    x();\n".repeat(40_000)));
    let mut large = HighlightCache::default();
    large.restore_folds(&big, Language::Rust, &[0]);
    assert_eq!(large.folds().folded_starts().len(), 0);
}

#[test]
fn an_over_cap_buffer_skips_building_its_text() {
    let mut cache = HighlightCache::default();
    assert!(cache.skip_large((Language::Rust, true), 3, MAX_HIGHLIGHT_BYTES + 1));
    assert!(cache.is_current(Language::Rust, true, 3));
    assert!(!cache.wants_text(Language::Rust, true, 3));
    assert!(!cache.skip_large((Language::Rust, true), 4, 10));
    cache.set_unlimited(true);
    assert!(!cache.skip_large((Language::Rust, true), 5, MAX_HIGHLIGHT_BYTES + 1));
}
