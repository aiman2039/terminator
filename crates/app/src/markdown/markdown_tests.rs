use super::html::{Link, prepare};
use super::previews::{Preview, Previews};
#[cfg(unix)]
use super::source::{MAX_DOCUMENT, Source, read_source, supported};
use super::source::{Mode, Revision, Snapshot};
use eframe::egui;
use egui_commonmark::{CommonMarkCache, CommonMarkViewer};
use pulldown_cmark::{Event, Parser, Tag};
#[cfg(unix)]
use std::path::Path;
#[cfg(unix)]
use std::time::Duration;
#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    use std::io::Read;

    fn snapshot(text: &str) -> Snapshot {
        Snapshot {
            path: crate::test_path("/docs/read me.md"),
            text: text.into(),
            revision: None,
            paused: false,
        }
    }

    #[test]
    fn a_long_preview_keeps_its_scroll_height_and_reaches_the_end_when_virtualized() {
        let source = (0..400).fold(String::new(), |mut source, n| {
            use std::fmt::Write as _;
            let _ = write!(source, "Paragraph {n:03} with some words.\n\n");
            source
        });
        let mut preview = Preview::default();
        preview.apply(Ok(prepare(snapshot(&source))));
        let ctx = egui::Context::default();
        let mut frame = |fraction: Option<f32>| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800.0, 700.0),
                    )),
                    ..Default::default()
                },
                |ui| {
                    preview.show_synced(super::super::previews::ShowSyncedInput {
                        ui,
                        sid: "long",
                        status_override: None,
                        scroll_fraction: fraction,
                    });
                },
            );
            output.textures_delta.clear();
            let texts = crate::app::painted_text(&output.shapes);
            (preview.cache_scroll_height_for_test(), texts)
        };
        // The first frame measures every block; later ones skip far ones.
        let (measured, _) = frame(None);
        let (culled, _) = frame(None);
        assert!(measured > 400.0 * 20.0, "{measured}");
        // Same scroll range, give or take the one item gap at the end.
        assert!((measured - culled).abs() <= 10.0, "{measured} vs {culled}");
        frame(Some(1.0));
        let (_, texts) = frame(Some(1.0));
        assert!(
            texts
                .iter()
                .any(|(pos, text)| text.contains("Paragraph 399") && pos.y < 700.0),
            "the last block paints at the end"
        );
    }

    #[test]
    fn preview_places_source_newlines_and_html_breaks_on_separate_rows() {
        fn rows(shape: &egui::Shape, out: &mut Vec<(f32, String)>) {
            match shape {
                egui::Shape::Vec(shapes) => {
                    for shape in shapes {
                        rows(shape, out);
                    }
                }
                egui::Shape::Text(text) => {
                    for row in &text.galley.rows {
                        out.push((
                            text.pos.y + row.pos.y,
                            row.glyphs.iter().map(|glyph| glyph.chr).collect(),
                        ));
                    }
                }
                _ => {}
            }
        }

        for (source, separate_lines) in [
            "Alpha\nBeta\nGamma",
            "Alpha\r\nBeta\r\nGamma",
            "Alpha<br>Beta<BR />Gamma",
            "Alpha<br><br>Beta<br>Gamma",
            "<p>Alpha<br/>Beta<br>Gamma</p>",
            "| Header |\n| --- |\n| Alpha<br>Beta<br/>Gamma |",
            "| Alpha<br>Beta<br>Gamma | Other |\n| --- | --- |\n| Body | Cell |",
            "| Header | Other |\n| --- | --- |\n| Alpha<br>Beta<br>Gamma | Cell |",
            "> Alpha\n> Beta\n> Gamma",
            "- Alpha\n  Beta\n  Gamma",
            "Alpha  \nBeta\\\nGamma",
        ]
        .into_iter()
        .map(|source| (source, true))
        .chain([(
            "| Header | Other |\n| --- | --- |\n| Alpha **Beta** Gamma | Cell |",
            false,
        )]) {
            let mut preview = Preview::default();
            preview.apply(Ok(prepare(snapshot(source))));
            let ctx = egui::Context::default();
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800.0, 700.0),
                    )),
                    ..Default::default()
                },
                |ui| {
                    preview.show(ui, "line-breaks");
                },
            );
            output.textures_delta.clear();
            let mut painted = Vec::new();
            for clipped in &output.shapes {
                rows(&clipped.shape, &mut painted);
            }
            let positions: Vec<_> = ["Alpha", "Beta", "Gamma"]
                .iter()
                .map(|word| {
                    painted
                        .iter()
                        .find(|(_, text)| text.contains(word))
                        .unwrap_or_else(|| panic!("Missing {word}: {source:?}: {painted:?}"))
                        .0
                })
                .collect();
            assert!(
                positions.windows(2).all(|pair| if separate_lines {
                    pair[0] < pair[1]
                } else {
                    pair[0] == pair[1]
                }),
                "Line breaks lost: {source:?}: {painted:?}"
            );
        }
    }

    #[test]
    fn ordered_list_numbers_align_with_the_first_text_line() {
        fn text_rows(shape: &egui::Shape, out: &mut Vec<(f32, String)>) {
            match shape {
                egui::Shape::Vec(shapes) => {
                    for shape in shapes {
                        text_rows(shape, out);
                    }
                }
                egui::Shape::Text(text) => {
                    for row in &text.galley.rows {
                        out.push((
                            text.pos.y
                                + row.pos.y
                                + row.glyphs.first().map_or(0.0, |glyph| glyph.pos.y),
                            row.glyphs.iter().map(|glyph| glyph.chr).collect(),
                        ));
                    }
                }
                _ => {}
            }
        }

        for source in [
            "1. Alpha\n2. Beta",
            "1. **Alpha**\n2. Beta",
            "1. `Alpha`\n2. `Beta`",
            "1. Alpha<br>continuation\n2. Beta",
            "1. Alpha\n   continuation\n2. Beta",
            "1. Alpha with enough words to wrap onto several lines in a narrow preview\n2. Beta",
            "1. Alpha\n\n2. Beta",
            "9. Alpha\n10. Beta",
            "1. Parent\n   1. Alpha\n   2. Beta",
        ] {
            let ctx = egui::Context::default();
            crate::appearance::install(&ctx);
            let mut preview = Preview::default();
            preview.apply(Ok(prepare(snapshot(source))));
            for _ in 0..3 {
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(340.0, 900.0),
                        )),
                        ..Default::default()
                    },
                    |ui| {
                        // A large control height must not change the text baseline.
                        ui.spacing_mut().interact_size.y = 32.0;
                        preview.show(ui, "ordered-list-alignment");
                    },
                );
                output.textures_delta.clear();
                let mut painted = Vec::new();
                for clipped in &output.shapes {
                    text_rows(&clipped.shape, &mut painted);
                }
                let numbered_rows: Vec<_> = painted
                    .iter()
                    .filter(|(_, text)| {
                        text.strip_suffix('.')
                            .is_some_and(|number| number.parse::<u64>().is_ok())
                    })
                    .collect();
                for word in ["Alpha", "Beta"] {
                    let (text_y, _) = painted
                        .iter()
                        .find(|(_, text)| text.contains(word))
                        .unwrap_or_else(|| panic!("Missing {word}: {source:?}: {painted:?}"));
                    assert!(
                        numbered_rows
                            .iter()
                            .any(|(number_y, _)| (text_y - number_y).abs() <= 1.0),
                        "Number and text do not align: {source:?}: {painted:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn extra_empty_lines_add_visible_space_between_blocks() {
        fn positions(shape: &egui::Shape, out: &mut Vec<(f32, String)>) {
            match shape {
                egui::Shape::Vec(shapes) => {
                    for shape in shapes {
                        positions(shape, out);
                    }
                }
                egui::Shape::Text(text) => {
                    for row in &text.galley.rows {
                        out.push((
                            text.pos.y + row.pos.y,
                            row.glyphs.iter().map(|glyph| glyph.chr).collect(),
                        ));
                    }
                }
                _ => {}
            }
        }

        for (before, after, separator) in [
            ("Alpha", "Beta", "\n"),
            ("Alpha", "Beta", "\r\n"),
            ("# Alpha", "Beta", "\n"),
            ("- Alpha", "- Beta", "\n"),
            ("> Alpha", " Beta", "\n>"),
            ("Alpha", "Beta", "<br>"),
            ("```text\nAlpha\n```", "Beta", "\n"),
        ] {
            let mut gaps = Vec::new();
            for newlines in 2..=4 {
                let source = format!("{before}{}{after}", separator.repeat(newlines));
                let ctx = egui::Context::default();
                crate::appearance::install(&ctx);
                let mut preview = Preview::default();
                preview.apply(Ok(prepare(snapshot(&source))));
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(800.0, 900.0),
                        )),
                        ..Default::default()
                    },
                    |ui| {
                        preview.show(ui, "blank-line-spacing");
                    },
                );
                output.textures_delta.clear();
                let mut painted = Vec::new();
                for clipped in &output.shapes {
                    positions(&clipped.shape, &mut painted);
                }
                let y = |word: &str| {
                    painted
                        .iter()
                        .find(|(_, text)| text.contains(word))
                        .unwrap_or_else(|| panic!("Missing {word}: {source:?}: {painted:?}"))
                        .0
                };
                gaps.push(y("Beta") - y("Alpha"));
            }
            assert!(
                gaps.windows(2).all(|pair| pair[1] - pair[0] >= 16.0),
                "Extra empty lines collapsed: {before:?}, {after:?}, {separator:?}: {gaps:?}"
            );
        }
    }

    /// One styled run of a label: its text and text format.
    type Run = (String, egui::text::TextFormat);

    /// A painted text row: where its glyphs are, its text, and the styled
    /// runs of the label it belongs to.
    type PaintedRow = (egui::Rect, String, Vec<Run>);

    /// Every painted text row of `source` in a `width` wide preview.
    fn painted_rows(source: &str, width: f32) -> Vec<PaintedRow> {
        fn collect(shape: &egui::Shape, out: &mut Vec<PaintedRow>) {
            match shape {
                egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| collect(shape, out)),
                egui::Shape::Text(text) => {
                    let job = &text.galley.job;
                    let runs: Vec<Run> = job
                        .sections
                        .iter()
                        .map(|section| {
                            let range = section.byte_range.start.0..section.byte_range.end.0;
                            let run = job.text.get(range).unwrap_or("");
                            (run.to_owned(), section.format.clone())
                        })
                        .collect();
                    for row in &text.galley.rows {
                        let (Some(first), Some(last)) = (row.glyphs.first(), row.glyphs.last())
                        else {
                            continue;
                        };
                        let x = text.pos.x + row.pos.x;
                        let y = text.pos.y + row.pos.y;
                        let rect = egui::Rect::from_x_y_ranges(
                            x + first.pos.x..=x + last.pos.x + last.advance_width,
                            y..=y + row.rect().height(),
                        );
                        let chars = row.glyphs.iter().map(|glyph| glyph.chr).collect();
                        out.push((rect, chars, runs.clone()));
                    }
                }
                _ => {}
            }
        }
        let mut rows = Vec::new();
        for clipped in &rendered_shapes(source, width) {
            collect(&clipped.shape, &mut rows);
        }
        rows
    }

    /// The text format of the painted run that contains `word`.
    fn run_format(rows: &[PaintedRow], word: &str) -> egui::text::TextFormat {
        rows.iter()
            .flat_map(|(_, _, runs)| runs)
            .find(|(text, _)| text.contains(word))
            .map(|(_, format)| format.clone())
            .unwrap_or_else(|| panic!("{word:?} is not painted: {rows:?}"))
    }

    /// Every shape of `source` in a `width` wide preview.
    fn rendered_shapes(source: &str, width: f32) -> Vec<egui::epaint::ClippedShape> {
        let ctx = egui::Context::default();
        crate::appearance::install(&ctx);
        let mut preview = Preview::default();
        preview.apply(Ok(prepare(snapshot(source))));
        let mut shapes = Vec::new();
        // A few frames, so nothing depends on a size from a frame before.
        for _ in 0..3 {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, 2000.0),
                    )),
                    ..Default::default()
                },
                |ui| {
                    preview.show(ui, "painted-rows");
                },
            );
            output.textures_delta.clear();
            shapes = output.shapes;
        }
        shapes
    }

    /// Every shape in `shapes`, nested ones included.
    fn flat_shapes(shapes: &[egui::epaint::ClippedShape]) -> Vec<egui::Shape> {
        fn flatten(shape: &egui::Shape, out: &mut Vec<egui::Shape>) {
            match shape {
                egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| flatten(shape, out)),
                shape => out.push(shape.clone()),
            }
        }
        let mut out = Vec::new();
        for clipped in shapes {
            flatten(&clipped.shape, &mut out);
        }
        out
    }

    fn painted<'a>(rows: &'a [PaintedRow], word: &str) -> &'a PaintedRow {
        rows.iter()
            .find(|(_, text, _)| text.contains(word))
            .unwrap_or_else(|| panic!("{word:?} is not painted: {rows:?}"))
    }

    #[test]
    fn one_blank_line_between_blocks_adds_no_extra_break() {
        let gap = |source: &str| {
            let rows = painted_rows(source, 800.0);
            painted(&rows, "Beta").0.min.y - painted(&rows, "Alpha").0.min.y
        };
        // A source line break inside one block is the baseline row step.
        let row = gap("Alpha  \nBeta");
        for source in [
            "Alpha\n\nBeta",
            "# Alpha\n\nBeta",
            "- Alpha\n\nBeta",
            "Alpha\n\n## Beta",
        ] {
            let gap = gap(source);
            assert!(gap <= row * 3.0, "{source:?}: gap {gap} vs row {row}");
        }
    }

    #[test]
    fn a_paragraph_after_a_nested_list_starts_its_own_row_at_the_item_text() {
        let rows = painted_rows(
            "- Parent item\n  - Nested item\n\n  After the nested list.\n",
            800.0,
        );
        let parent = painted(&rows, "Parent item").0;
        let nested = painted(&rows, "Nested item").0;
        let after = painted(&rows, "After the nested").0;
        assert!(
            after.min.y >= nested.max.y,
            "{nested:?} and {after:?} share a row"
        );
        assert!(
            (after.min.x - parent.min.x).abs() < 1.0,
            "not at the item text: parent {parent:?}, after {after:?}"
        );
    }

    #[test]
    fn long_table_cells_wrap_inside_the_column_and_rows_never_overlap() {
        let long = "words that need several lines in a narrow column ".repeat(3);
        let source = format!(
            "| Item | Data? | Notes |\n|---|---|---|\n| one | Partial | {long} |\n| two | Yes | {long} |\n"
        );
        let width = 500.0;
        let rows = painted_rows(&source, width);
        let table: Vec<_> = rows
            .iter()
            .filter(|(_, text, _)| !text.contains("headings"))
            .collect();
        for (index, (rect, text, _)) in table.iter().enumerate() {
            assert!(rect.max.x <= width, "{text:?} runs past the pane: {rect:?}");
            for (other, other_text, _) in table.iter().skip(index.saturating_add(1)) {
                assert!(
                    !rect.shrink(0.5).intersects(other.shrink(0.5)),
                    "{text:?} {rect:?} overlaps {other_text:?} {other:?}"
                );
            }
        }
        // A short cell starts on its row's first line.
        assert_eq!(
            painted(&rows, "Partial").0.min.y,
            painted(&rows, "one").0.min.y
        );
        // Columns do not touch.
        let gap = painted(&rows, "Data?").0.min.x - painted(&rows, "Item").0.max.x;
        assert!(gap >= 8.0, "column gap {gap}");
    }

    #[test]
    fn bold_text_and_table_headers_use_the_bold_face() {
        let rows = painted_rows("Plain **Bold** text.\n\n| Head |\n|---|\n| cell |\n", 800.0);
        let bold = egui::FontFamily::Name("Semibold".into());
        let family = |word: &str| run_format(&rows, word).font_id.family;
        assert_eq!(family("Bold"), bold);
        assert_eq!(family("Head"), bold);
        assert_ne!(family("Plain"), bold);
        assert_ne!(family("cell"), bold);
    }

    #[test]
    fn a_full_stop_after_bold_text_stays_with_the_bold_word() {
        // At every width the full stop paints right after "project", on
        // the same row: never alone at the start of the next row.
        for width in (160..=420).step_by(4) {
            let width = width as f32;
            let rows = painted_rows("A small **sample project**.\n", width);
            assert!(
                rows.iter().any(|(_, text, _)| text.contains("project.")),
                "width {width}: {rows:?}"
            );
            assert!(
                !rows.iter().any(|(_, text, _)| text.trim() == "."),
                "width {width}: the full stop wraps alone: {rows:?}"
            );
        }
    }

    #[test]
    fn task_list_items_show_the_checkbox_without_a_bullet() {
        let bullets = |source: &str| {
            flat_shapes(&rendered_shapes(source, 800.0))
                .iter()
                .filter(|shape| matches!(shape, egui::Shape::Circle(_)))
                .count()
        };
        assert_eq!(bullets("- [x] Auth\n- [ ] Billing\n"), 0);
        assert_eq!(bullets("- [x] Auth\n- Plain\n"), 1, "a plain item keeps it");
        assert_eq!(bullets("- Parent\n  - [ ] Nested task\n"), 1);
    }

    #[test]
    fn tables_fill_the_content_width_with_a_quiet_header_and_row_rules() {
        let source = "| Route | Status |\n|---|---|\n| /home | ok |\n| /pay | ok |\n";
        let width = 800.0;
        let rows = painted_rows(source, width);
        // Columns spread over the content width.
        let status = painted(&rows, "Status").0;
        assert!(status.min.x > width * 0.35, "Status at {status:?}");
        assert_eq!(painted(&rows, "ok").0.min.x, status.min.x);
        // A muted header.
        let ctx = egui::Context::default();
        crate::appearance::install(&ctx);
        let weak = ctx.global_style().visuals.weak_text_color();
        assert_eq!(run_format(&rows, "Route").color, weak);
        assert_ne!(run_format(&rows, "/home").color, weak);
        let shapes = flat_shapes(&rendered_shapes(source, width));
        // No outer box and no stripe fill around or in the table (the
        // preview's status pill paints below it).
        let table = painted(&rows, "Route")
            .0
            .union(painted(&rows, "/pay").0)
            .expand(8.0);
        let boxes = shapes
            .iter()
            .filter(|shape| match shape {
                egui::Shape::Rect(rect) => {
                    rect.rect.intersects(table)
                        && (rect.fill.a() > 0
                            || (rect.stroke.width > 0.0 && rect.stroke.color.a() > 0))
                }
                _ => false,
            })
            .count();
        assert_eq!(boxes, 0, "{shapes:?}");
        // A rule under the header and one between the two body rows.
        let rules = shapes
            .iter()
            .filter(|shape| match shape {
                egui::Shape::LineSegment { points, .. } => table.contains(points[0]),
                _ => false,
            })
            .count();
        assert_eq!(rules, 2, "{shapes:?}");
    }

    #[test]
    fn line_break_conversion_preserves_code_and_table_structure() {
        let code =
            "`Alpha<br>Beta`\n\n```text\nAlpha\n<br>\nBeta\n```\n\n    Alpha\n    <br>\n    Beta\n";
        assert_eq!(prepare(snapshot(code)).text, code);

        let doc = prepare(snapshot(
            "| A | B |\n| --- | --- |\n| One<br><br>Two | Three |",
        ));
        let events: Vec<_> = Parser::new_ext(&doc.text, pulldown_cmark::Options::all()).collect();
        assert_eq!(
            events
                .iter()
                .filter(|e| matches!(e, Event::Start(Tag::TableCell)))
                .count(),
            4
        );
        let text: String = events
            .iter()
            .filter_map(|event| match event {
                Event::Text(text) => Some(text.as_ref()),
                _ => None,
            })
            .collect();
        assert!(text.contains("One\n\nTwo"), "{text:?}");
    }

    #[test]
    fn readme_style_html_renders_as_text_not_literal_tags() {
        let doc = prepare(snapshot(
            "<p align=\"center\">\n  <img src=\"logo.png\" alt=\"Terminator app icon\" width=\"128\" height=\"128\">\n</p>\n\n<h1 align=\"center\">Terminator</h1>\n\n<p align=\"center\">Your terminals.<br>For macOS and Linux.</p>\n\n<a href=\"https://example.com/ci\"><img src=\"https://example.com/badge.svg\" alt=\"CI\"></a>",
        ));
        assert!(
            !doc.text.contains('<'),
            "raw HTML leaked into preview: {:?}",
            doc.text
        );
        assert!(doc.text.contains("# Terminator"), "{:?}", doc.text);
        assert!(
            doc.text.contains("Image: Terminator app icon"),
            "{:?}",
            doc.text
        );
        assert!(doc.text.contains("Image: CI"), "{:?}", doc.text);
        // The converted document must still render without panicking.
        let ctx = egui::Context::default();
        let mut cache = CommonMarkCache::default();
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(600.0, 800.0),
                )),
                ..Default::default()
            },
            |ui| {
                CommonMarkViewer::new().show(ui, &mut cache, &doc.text);
            },
        );
        output.textures_delta.clear();
    }

    #[test]
    fn mermaid_preview_uploads_diagram_and_keeps_links() {
        let doc = prepare(snapshot(
            "# Flow\n\n```mermaid\nflowchart LR\n  A --> B\n```\n\n[Next](next.md)\n",
        ));
        assert_eq!(doc.mermaid.len(), 1);
        let mut preview = Preview::default();
        preview.apply(Ok(doc));
        let ctx = egui::Context::default();
        crate::appearance::install(&ctx);
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 700.0),
                )),
                ..Default::default()
            },
            |ui| {
                preview.show(ui, "mermaid-preview");
            },
        );
        assert_eq!(preview.mermaid_textures.len(), 1);
        assert_eq!(preview.cache.get_link_hook("next.md"), Some(false));
        output.textures_delta.clear();
    }

    #[test]
    fn diff_snapshots_resolve_links_refresh_and_release_resources() {
        let ctx = egui::Context::default();
        let mut previews = Previews::new(&ctx);
        let path = &crate::test_path("/repo/docs/readme.md");
        previews.begin_frame();
        previews.snapshot(
            "diff:left",
            path,
            "[Next](../next.md) ![pic](images/a.png) [bad](command:run)",
        );
        previews.wait_prepared();
        let preview = &previews.entries["diff:left"];
        let doc = preview.document.as_ref().unwrap();
        assert_eq!(
            doc.links["../next.md"],
            Some(Link::File(crate::test_path("/repo/next.md")))
        );
        assert_eq!(doc.links["command:run"], None);
        assert!(doc.images.contains(&format!(
            "markdown-image:{}",
            url::Url::from_file_path(crate::test_path("/repo/docs/images/a.png")).unwrap()
        )));
        assert_eq!(preview.cache.get_link_hook("../next.md"), Some(false));
        previews.snapshot("diff:right", path, "# Right snapshot");
        previews.end_frame(&ctx);
        assert_eq!(previews.entries.len(), 2);
        previews.begin_frame();
        previews.snapshot("diff:left", path, "[New](new.md)");
        previews.wait_prepared();
        let preview = &previews.entries["diff:left"];
        assert!(
            !preview
                .document
                .as_ref()
                .unwrap()
                .links
                .contains_key("../next.md")
        );
        assert_eq!(preview.cache.get_link_hook("../next.md"), None);
        assert_eq!(preview.cache.get_link_hook("new.md"), Some(false));
        previews.end_frame(&ctx);
        assert_eq!(previews.entries.len(), 1);
        previews.begin_frame();
        previews.end_frame(&ctx);
        assert_eq!(previews.entries.len(), 0);
    }

    #[cfg(unix)]
    #[test]
    #[cfg(unix)]
    fn blocking_editor_uses_saved_file_and_preserves_the_last_unsaved_preview() {
        use std::{io::Write, os::unix::net::UnixListener};
        let dir = tempfile::tempdir().unwrap();
        let source = Source {
            session: "editor".into(),
            path: dir.path().join("README.md"),
            socket: dir.path().join("nvim.sock"),
        };
        std::fs::write(&source.path, "# Saved file").unwrap();
        let listener = UnixListener::bind(&source.socket).unwrap();
        let server = std::thread::spawn(move || {
            for _ in 0..2 {
                let (mut peer, _) = listener.accept().unwrap();
                let request: serde_json::Value = rmp_serde::from_read(&mut peer).unwrap();
                assert_eq!(request[2], "nvim_get_mode");
                peer.write_all(
                    &rmp_serde::to_vec(&(
                        1,
                        1,
                        serde_json::Value::Null,
                        serde_json::json!({"mode":"rm","blocking":true}),
                    ))
                    .unwrap(),
                )
                .unwrap();
                // The client must close without queuing an evaluation behind the prompt.
                let mut byte = [0];
                assert_eq!(peer.read(&mut byte).unwrap(), 0);
            }
        });
        let saved = read_source(&source, None).unwrap().unwrap();
        assert_eq!(saved.text, "# Saved file");
        assert_eq!(prepare(saved).status, "Saved file · live preview paused");
        let mut dirty = snapshot("# Unsaved edits");
        dirty.revision = Some(Revision {
            buffer: 1,
            tick: 2,
            modified: true,
        });
        let preserved = read_source(&source, Some(&dirty)).unwrap().unwrap();
        assert_eq!(preserved.text, "# Unsaved edits");
        assert_eq!(
            prepare(preserved).status,
            "Unsaved preview · live updates paused"
        );
        assert_eq!(
            std::fs::read_to_string(&source.path).unwrap(),
            "# Saved file"
        );
        server.join().unwrap();
    }

    #[test]
    fn markdown_defaults_to_preview_and_explicit_edit_mode_is_persisted() {
        let mut preferences = crate::preferences::UiPreferences::default();
        assert_eq!(
            preferences
                .markdown_modes
                .get("new")
                .copied()
                .unwrap_or_default(),
            Mode::Preview
        );
        preferences
            .markdown_modes
            .insert("editor".into(), Mode::Edit);
        let restored: crate::preferences::UiPreferences =
            serde_json::from_str(&serde_json::to_string(&preferences).unwrap()).unwrap();
        assert_eq!(restored.markdown_modes["editor"], Mode::Edit);
    }

    #[test]
    #[cfg(unix)]
    fn refresh_during_a_prompt_keeps_the_cached_unsaved_document() {
        use std::{io::Write, os::unix::net::UnixListener, time::Instant};
        let dir = tempfile::tempdir().unwrap();
        let source = Source {
            session: "editor".into(),
            path: dir.path().join("README.md"),
            socket: dir.path().join("nvim.sock"),
        };
        std::fs::write(&source.path, "# Saved").unwrap();
        let listener = UnixListener::bind(&source.socket).unwrap();
        let path = source.path.clone();
        let server = std::thread::spawn(move || {
            for blocked in [false, true] {
                let (mut peer, _) = listener.accept().unwrap();
                peer.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
                let request: serde_json::Value = rmp_serde::from_read(&mut peer).unwrap();
                assert_eq!(request[2], "nvim_get_mode");
                peer.write_all(
                    &rmp_serde::to_vec(&(
                        1,
                        1,
                        serde_json::Value::Null,
                        serde_json::json!({"mode":"n","blocking":blocked}),
                    ))
                    .unwrap(),
                )
                .unwrap();
                if !blocked {
                    let request: serde_json::Value = rmp_serde::from_read(&mut peer).unwrap();
                    assert_eq!(request[2], "nvim_exec_lua");
                    let response = serde_json::json!({"path":path,"text":"# Unsaved","revision":{"buffer":1,"tick":2,"modified":true}}).to_string();
                    peer.write_all(
                        &rmp_serde::to_vec(&(1, 2, serde_json::Value::Null, response)).unwrap(),
                    )
                    .unwrap();
                }
            }
        });
        let ctx = egui::Context::default();
        let mut previews = Previews::new(&ctx);
        for paused in [false, true] {
            if paused {
                previews.refresh(&ctx);
            }
            let started = Instant::now();
            loop {
                previews.begin_frame();
                previews.retain("editor");
                previews.watch(source.clone());
                previews.end_frame(&ctx);
                if previews.entries["editor"]
                    .document
                    .as_ref()
                    .is_some_and(|d| d.status.contains("paused") == paused)
                {
                    break;
                }
                assert!(
                    started.elapsed() < Duration::from_secs(2),
                    "Preview error: {:?}",
                    previews.entries["editor"].error
                );
                std::thread::sleep(Duration::from_millis(5));
            }
            assert_eq!(
                previews.entries["editor"].document.as_ref().unwrap().text,
                "# Unsaved"
            );
        }
        server.join().unwrap();
    }

    #[test]
    fn relative_links_and_images_resolve_against_the_document() {
        let doc = prepare(snapshot(
            "[Next](nested/next%20file.md)\n\n![a **picture**](<images/a ) b.png>)\n\n![Reference][photo]\n\n[photo]: ../photo.png\n\n`![literal](no.png)`",
        ));
        assert_eq!(
            doc.links["nested/next%20file.md"],
            Some(Link::File(crate::test_path("/docs/nested/next file.md")))
        );
        assert!(
            doc.images.contains(&format!(
                "markdown-image:{}",
                url::Url::from_file_path(crate::test_path("/docs/images/a ) b.png")).unwrap()
            )),
            "{:?}",
            doc.images
        );
        assert!(doc.images.contains(&format!(
            "markdown-image:{}",
            url::Url::from_file_path(crate::test_path("/photo.png")).unwrap()
        )));
        let rendered_images = Parser::new(&doc.text)
            .filter(|e| matches!(e, Event::Start(Tag::Image { .. })))
            .count();
        assert_eq!(rendered_images, 2);
        assert!(doc.text.contains("`![literal](no.png)`"));
        assert!(doc.text.contains("![a picture](<markdown-image:"));
    }

    #[test]
    fn preview_links_do_not_execute_arbitrary_url_schemes_or_fetch_remote_images() {
        let doc = prepare(snapshot(
            "[bad](javascript:alert) [shell](command:run) [web](https://example.com) [section](#title) ![remote](https://example.com/a.png)",
        ));
        assert_eq!(doc.links["javascript:alert"], None);
        assert_eq!(doc.links["command:run"], None);
        assert_eq!(
            doc.links["https://example.com"],
            Some(Link::Web("https://example.com/".into()))
        );
        assert!(!doc.links.contains_key("#title"));
        assert_eq!(doc.images.len(), 0);
        assert!(doc.text.contains("Image: remote"));
    }

    #[test]
    fn links_inside_raw_html_blocks_get_the_scheme_allowlist() {
        let doc = prepare(snapshot("<div>\n[docs](smb://host/share)\n</div>\n"));
        assert!(doc.text.contains("smb://host/share"));
        assert_eq!(doc.links["smb://host/share"], None);
    }

    #[test]
    fn bare_web_urls_become_links_outside_code_and_existing_links() {
        let doc = prepare(snapshot(
            "See https://example.com/a_b__c+d now.\n\n[x](https://example.com/y) `https://example.com/code`\n\n```\nhttps://example.com/block\n```\n\nftp://example.com/file",
        ));
        assert!(doc.text.contains("See <https://example.com/a_b__c+d> now."));
        assert_eq!(
            doc.links["https://example.com/a_b__c+d"],
            Some(Link::Web("https://example.com/a_b__c+d".into()))
        );
        assert!(doc.text.contains("[x](https://example.com/y)"));
        assert!(doc.text.contains("`https://example.com/code`"));
        assert!(doc.text.contains("\nhttps://example.com/block\n"));
        assert!(!doc.text.contains("<ftp:"));
    }

    #[cfg(unix)]
    #[test]
    #[cfg(unix)]
    fn saved_file_preview_reports_changes_missing_files_and_size_limits() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("file.MD");
        let source = Source {
            session: "fixture".into(),
            path: path.clone(),
            socket: dir.path().join("missing.sock"),
        };
        std::fs::write(&path, "# First").unwrap();
        let first = read_source(&source, None).unwrap().unwrap();
        assert_eq!(first.text, "# First");
        assert_eq!(prepare(first).status, "Saved file");
        std::fs::write(&path, "# Changed").unwrap();
        assert_eq!(
            read_source(&source, None).unwrap().unwrap().text,
            "# Changed"
        );
        std::fs::File::create(&path)
            .unwrap()
            .set_len(MAX_DOCUMENT as u64 + 1)
            .unwrap();
        assert!(
            read_source(&source, None)
                .unwrap_err()
                .to_string()
                .contains("1 MiB")
        );
        std::fs::write(&path, [255]).unwrap();
        assert!(
            read_source(&source, None)
                .unwrap_err()
                .to_string()
                .contains("UTF-8")
        );
        std::fs::remove_file(&path).unwrap();
        assert!(read_source(&source, None).is_err());
        assert!(supported(&path));
        assert!(!supported(Path::new("file.mdx")));
        assert!(!supported(Path::new("file.rs")));
    }

    #[test]
    fn stale_preview_updates_cannot_replace_a_newer_watch() {
        let ctx = egui::Context::default();
        let mut previews = Previews::new(&ctx);
        let (tx, rx) = tokio::sync::mpsc::channel(8);
        previews.results = rx;
        previews.generation = 2;
        previews.entries.insert("editor".into(), Preview::default());
        tx.try_send((1, "editor".into(), Ok(prepare(snapshot("old")))))
            .unwrap();
        previews.begin_frame();
        assert!(previews.entries["editor"].document.is_none());
        tx.try_send((2, "editor".into(), Ok(prepare(snapshot("new")))))
            .unwrap();
        previews.begin_frame();
        assert_eq!(
            previews.entries["editor"].document.as_ref().unwrap().text,
            "new"
        );
        previews.end_frame(&ctx);
        assert_eq!(previews.entries.len(), 0);
    }

    #[test]
    fn refresh_failure_keeps_last_preview_and_recovery_clears_the_error() {
        let mut preview = Preview::default();
        let mut dirty = snapshot("# Unsaved");
        dirty.revision = Some(Revision {
            buffer: 1,
            tick: 3,
            modified: true,
        });
        preview.apply(Ok(prepare(dirty)));
        assert_eq!(preview.document.as_ref().unwrap().status, "Unsaved changes");
        preview.apply(Err("Editor temporarily unavailable".into()));
        assert_eq!(preview.document.as_ref().unwrap().text, "# Unsaved");
        preview.apply(Ok(prepare(snapshot("# Recovered"))));
        assert!(preview.error.is_none());
    }

    #[test]
    fn clicking_preview_suspends_editor_keyboard_focus() {
        let ctx = egui::Context::default();
        let mut preview = Preview {
            preview_rect: egui::Rect::from_min_max(
                egui::pos2(100.0, 0.0),
                egui::pos2(200.0, 100.0),
            ),
            ..Default::default()
        };
        let mut output = ctx.run_ui(
            egui::RawInput {
                events: vec![egui::Event::PointerButton {
                    pos: egui::pos2(150.0, 40.0),
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::default(),
                }],
                ..Default::default()
            },
            |ui| preview.pointer_focus(ui),
        );
        output.textures_delta.clear();
        assert!(!preview.editor_focused);
    }
    #[test]
    fn remote_snapshots_never_load_local_file_links_or_images() {
        let ctx = egui::Context::default();
        let mut previews = Previews::new(&ctx);
        previews.begin_frame();
        previews.snapshot("remote-md",&crate::test_path("/__terminator_remote__/readme.md"),"![local](file:///private/secret.png) [local](file:///private/secret.txt) [web](https://example.com)");
        previews.wait_prepared();
        let doc = previews.entries["remote-md"].document.as_ref().unwrap();
        assert_eq!(doc.images.len(), 0);
        assert_eq!(doc.links["file:///private/secret.txt"], None);
        assert_eq!(
            doc.links["https://example.com"],
            Some(Link::Web("https://example.com/".into()))
        );
    }
}
