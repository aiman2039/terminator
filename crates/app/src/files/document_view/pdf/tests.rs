use super::layout::{self, Lru};
use super::{PdfResult, PdfState, Pdfs, Pending, render};
use crate::document_view::DocumentKind;
use eframe::egui;
use std::{path::Path, sync::Arc};
use terminator_core::async_service::CancellationToken;

/// Two pages: 200 × 100 points with a blue box, then 100 × 300 points.
const TWO_PAGES: &[u8] = include_bytes!("two_pages.pdf");

/// A one-page PDF with `media_box`, with a correct cross-reference table.
fn one_page(media_box: &str) -> Vec<u8> {
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [{media_box}] >>"),
    ];
    let mut out = String::from("%PDF-1.4\n");
    let mut offsets = Vec::new();
    for (number, body) in (1..).zip(&objects) {
        offsets.push(out.len());
        out.push_str(&format!("{number} 0 obj\n{body}\nendobj\n"));
    }
    let xref = out.len();
    out.push_str("xref\n0 4\n0000000000 65535 f \n");
    for offset in offsets {
        out.push_str(&format!("{offset:010} 00000 n \n"));
    }
    out.push_str(&format!(
        "trailer\n<< /Size 4 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n"
    ));
    out.into_bytes()
}

#[test]
fn pdf_files_open_in_the_pdf_viewer_whatever_the_case() {
    for name in ["a.pdf", "a.PDF", "dir/b.Pdf"] {
        assert_eq!(
            DocumentKind::for_path(Path::new(name)),
            Some(DocumentKind::Pdf)
        );
    }
    for name in ["pdf", "a.pdf.txt", "a.pd"] {
        assert_ne!(
            DocumentKind::for_path(Path::new(name)),
            Some(DocumentKind::Pdf)
        );
    }
}

#[test]
fn fixture_gives_its_page_count_sizes_and_pixels() {
    let document = render::parse(TWO_PAGES.to_vec()).unwrap();
    assert_eq!(document.pages(), 2);
    assert_eq!(
        document.sizes,
        [egui::vec2(200.0, 100.0), egui::vec2(100.0, 300.0)]
    );
    let image = render::render(&document, 0, 1.0).unwrap();
    assert_eq!(image.resolution(), [200, 100]);
    // The box is filled from (10, 10) to (90, 50) in PDF space (y up).
    // Rows are 200 pixels wide: (50, 70) is in the box, (150, 20) is not.
    assert_eq!(image.pixels()[14_050], egui::Color32::from_rgb(0, 0, 255));
    assert_eq!(image.pixels()[4_150], egui::Color32::WHITE);
    let scaled = render::render(&document, 1, 2.0).unwrap();
    assert_eq!(scaled.resolution(), [200, 600]);
    assert!(render::render(&document, 2, 1.0).is_err());
}

#[test]
fn corrupt_empty_and_encrypted_pdfs_give_a_message() {
    let error = render::parse(b"not a pdf at all".to_vec()).err().unwrap();
    assert!(error.to_string().contains("not a valid PDF"), "{error}");
    use hayro::hayro_syntax::{DecryptionError, LoadPdfError};
    assert_eq!(
        render::load_error(LoadPdfError::Decryption(DecryptionError::PasswordProtected)),
        "The PDF is password protected."
    );
    assert!(
        render::load_error(LoadPdfError::Decryption(
            DecryptionError::UnsupportedAlgorithm
        ))
        .contains("encrypted")
    );
}

#[test]
fn oversize_files_are_refused_before_parsing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("big.pdf");
    std::fs::write(&path, TWO_PAGES).unwrap();
    let cancel = CancellationToken::new();
    let limit = TWO_PAGES.len();
    assert_eq!(render::read(&path, limit, &cancel).unwrap(), TWO_PAGES);
    let error = render::read(&path, limit.saturating_sub(1), &cancel).unwrap_err();
    assert!(error.to_string().contains("larger than"), "{error}");
    assert!(render::read(dir.path(), limit, &cancel).is_err());
}

#[test]
fn huge_media_box_renders_within_the_side_limit() {
    let document = render::parse(one_page("0 0 1000000 500000")).unwrap();
    let size = document.sizes[0];
    assert_eq!(document.layout_size(0), egui::vec2(14_400.0, 14_400.0));
    let scale = layout::render_scale(size.x, size.y, layout::MAX_ZOOM, 2.0).unwrap();
    let image = render::render(&document, 0, scale).unwrap();
    assert!(
        image.resolution()[0] <= 4096 && image.resolution()[1] <= 4096,
        "{:?}",
        image.resolution()
    );
    // A scale past the limit is refused instead of allocating.
    assert!(render::render(&document, 0, 1.0).is_err());
}

#[test]
fn zoom_stays_inside_its_limits() {
    assert_eq!(layout::clamp_zoom(0.01), layout::MIN_ZOOM);
    assert_eq!(layout::clamp_zoom(100.0), layout::MAX_ZOOM);
    assert_eq!(layout::clamp_zoom(f32::NAN), 1.0);
    assert_eq!(layout::zoom_step(layout::MAX_ZOOM, true), layout::MAX_ZOOM);
    assert_eq!(layout::zoom_step(1.0, true), 1.25);
    assert_eq!(layout::zoom_step(1.25, false), 1.0);
    assert_eq!(layout::fit_zoom(200.0, 224.0), 1.0);
    assert_eq!(layout::fit_zoom(0.0, 1.0e9), layout::MAX_ZOOM);
}

#[test]
fn render_scale_caps_the_longest_side_and_refuses_empty_pages() {
    assert_eq!(layout::render_scale(100.0, 50.0, 1.0, 2.0), Some(2.0));
    let scale = layout::render_scale(10_000.0, 100.0, 5.0, 2.0).unwrap();
    assert!(10_000.0 * scale <= layout::MAX_SIDE);
    assert_eq!(layout::render_scale(0.0, 100.0, 1.0, 1.0), None);
    assert_eq!(layout::render_scale(f32::INFINITY, 1.0, 1.0, 1.0), None);
    // So thin that one side would get no pixel.
    assert_eq!(layout::render_scale(1.0e7, 1.0, 1.0, 1.0), None);
    assert!(layout::close_enough(1.05, 1.0) && !layout::close_enough(1.25, 1.0));
}

#[test]
fn page_places_follow_the_zoom_and_map_offsets_back_to_pages() {
    let (tops, total) = layout::page_tops([100.0, 300.0], 2.0);
    assert_eq!(tops, [layout::GAP, 2.0 * layout::GAP + 200.0]);
    assert_eq!(total, 3.0 * layout::GAP + 800.0);
    assert_eq!(layout::page_at(&tops, 0.0), 0);
    assert_eq!(layout::page_at(&tops, 250.0), 1);
    assert_eq!(layout::page_at(&tops, 1.0e9), 1);
    assert_eq!(super::view::page_after(0, 2, egui::Key::PageUp), 0);
    assert_eq!(super::view::page_after(0, 2, egui::Key::PageDown), 1);
    assert_eq!(super::view::page_after(1, 2, egui::Key::PageDown), 1);
    assert_eq!(super::view::page_after(0, 2, egui::Key::End), 1);
    assert_eq!(super::view::page_after(1, 2, egui::Key::Home), 0);
}

#[test]
fn lru_keeps_the_most_recently_used_entries() {
    let mut lru = Lru::new(2);
    lru.insert(1, "a");
    lru.insert(2, "b");
    assert_eq!(lru.get(&1), Some(&"a"));
    lru.insert(3, "c");
    assert_eq!(lru.len(), 2);
    assert_eq!(
        lru.get(&2),
        None,
        "the least recently used entry goes first"
    );
    assert_eq!(lru.get(&1), Some(&"a"));
    lru.insert(1, "z");
    assert_eq!(lru.len(), 2);
    assert_eq!(lru.get(&1), Some(&"z"));
}

fn pending(generation: u64, scale: f32) -> Pending {
    Pending {
        generation,
        cancel: CancellationToken::new(),
        scale,
    }
}

#[test]
fn page_textures_are_capped_and_stale_renders_are_dropped() {
    let ctx = egui::Context::default();
    let path = Path::new("/doc.pdf");
    let mut pdfs = Pdfs::default();
    let mut state = PdfState::default();
    state.document = Some(Arc::new(render::parse(TWO_PAGES.to_vec()).unwrap()));
    for (page, generation) in (0..12).zip(100..) {
        state.renders.insert(page, pending(generation, 1.0));
    }
    pdfs.entries.insert(path.into(), state);
    let image = || {
        Ok(PdfResult::Page(egui::ColorImage::filled(
            [2, 2],
            egui::Color32::RED,
        )))
    };
    // A generation that nothing waits for changes nothing.
    pdfs.finished(&ctx, 7, image());
    for generation in 100..112 {
        pdfs.finished(&ctx, generation, image());
    }
    let state = pdfs.entries.get_mut(path).unwrap();
    assert_eq!(state.textures.len(), super::MAX_TEXTURES);
    assert_eq!(state.renders.len(), 0);
    assert!(state.texture(0).is_none() && state.texture(11).is_some());
    assert!(!state.needs_render(11, 1.0) && state.needs_render(11, 2.0));
    // A page that scrolled away loses its pending render.
    let cancel = CancellationToken::new();
    state.renders.insert(
        1,
        Pending {
            generation: 200,
            cancel: cancel.clone(),
            scale: 1.0,
        },
    );
    state.keep_renders(&[0].into_iter().collect());
    assert!(cancel.is_cancelled());
    assert_eq!(state.renders.len(), 0);
}

#[test]
fn a_failed_load_shows_its_error_and_a_cancelled_one_is_asked_again() {
    let ctx = egui::Context::default();
    let path = Path::new("/bad.pdf");
    let mut pdfs = Pdfs::default();
    let mut state = PdfState::default();
    state.load = Some(pending(5, 0.0));
    pdfs.entries.insert(path.into(), state);
    pdfs.cancelled(5);
    assert!(!pdfs.entries[path].loading());
    pdfs.entries.get_mut(path).unwrap().load = Some(pending(6, 0.0));
    pdfs.finished(&ctx, 6, Err("The file is not a valid PDF.".into()));
    let state = &pdfs.entries[path];
    assert_eq!(state.error.as_deref(), Some("The file is not a valid PDF."));
    assert!(state.document.is_none() && !state.loading());
}
