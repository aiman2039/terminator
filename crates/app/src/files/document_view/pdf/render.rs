//! Reads, parses and rasterizes PDF files with `hayro`. Every function
//! here runs on the file or CPU pool, never in a paint callback. hayro
//! only draws page content: it runs no PDF JavaScript, no actions and
//! follows no links.
use super::layout;
use anyhow::{Context, Result, anyhow, bail, ensure};
use eframe::egui;
use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::{DecryptionError, LoadPdfError, Pdf};
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings};
use std::path::Path;
use terminator_core::async_service::{self, CancellationToken};

/// Largest PDF file the viewer reads.
pub const MAX_READ: usize = 256 * 1024 * 1024;

/// A parsed PDF and the size of each page.
pub struct Document {
    pdf: Pdf,
    /// Page sizes in points after rotation, as the file gives them.
    pub sizes: Vec<egui::Vec2>,
}

impl Document {
    pub fn pages(&self) -> usize {
        self.sizes.len()
    }

    /// Page `index` size for layout, inside `layout::MAX_PAGE_POINTS`.
    pub fn layout_size(&self, index: usize) -> egui::Vec2 {
        self.sizes
            .get(index)
            .map_or(egui::Vec2::splat(1.0), |size| {
                egui::vec2(layout::page_side(size.x), layout::page_side(size.y))
            })
    }
}

/// The bytes of `path`; a file larger than `limit` is refused.
pub fn read(path: &Path, limit: usize, cancel: &CancellationToken) -> Result<Vec<u8>> {
    #[cfg(unix)]
    use std::os::unix::fs::OpenOptionsExt;
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    // Avoid blocking on FIFOs; Windows has no equivalent flag.
    #[cfg(unix)]
    options.custom_flags(libc::O_NONBLOCK);
    let file = options.open(path).context("Open PDF")?;
    let metadata = file.metadata()?;
    ensure!(metadata.is_file(), "The PDF is not a regular file.");
    let too_large = || anyhow!("The PDF is larger than {} MiB.", limit / (1024 * 1024));
    if usize::try_from(metadata.len()).map_or(true, |len| len > limit) {
        return Err(too_large());
    }
    let bytes = async_service::read_chunks(file, limit.saturating_add(1), cancel)?;
    if bytes.len() > limit {
        return Err(too_large());
    }
    Ok(bytes)
}

/// Parses `bytes`; an encrypted, corrupt or empty PDF is an error.
pub fn parse(bytes: Vec<u8>) -> Result<Document> {
    let pdf = Pdf::new(bytes).map_err(|error| anyhow!(load_error(error)))?;
    let sizes: Vec<_> = pdf
        .pages()
        .iter()
        .map(|page| {
            let (width, height) = page.render_dimensions();
            egui::vec2(width, height)
        })
        .collect();
    ensure!(!sizes.is_empty(), "The PDF has no pages.");
    Ok(Document { pdf, sizes })
}

/// The message for a PDF that does not load.
pub fn load_error(error: LoadPdfError) -> &'static str {
    match error {
        LoadPdfError::Decryption(DecryptionError::PasswordProtected) => {
            "The PDF is password protected."
        }
        LoadPdfError::Decryption(_) => "The PDF is encrypted and cannot be read.",
        LoadPdfError::Invalid => "The file is not a valid PDF.",
    }
}

/// Page `index` at `scale` pixels per point, on white. `scale` must come
/// from `layout::render_scale`, which keeps each side at most
/// `layout::MAX_SIDE`.
pub fn render(document: &Document, index: usize, scale: f32) -> Result<egui::ColorImage> {
    let page = document.pdf.pages().get(index).context("No such page")?;
    let size = document.sizes.get(index).context("No such page")?;
    let fits = scale.is_finite()
        && size.x.is_finite()
        && size.y.is_finite()
        && size.x.min(size.y) * scale >= 1.0
        && size.x.max(size.y) * scale <= layout::MAX_SIDE + 1.0;
    if !fits {
        bail!("The page size cannot be shown.");
    }
    let pixmap = hayro::render(
        page,
        &RenderCache::new(),
        &InterpreterSettings::default(),
        &RenderSettings::default(),
        &PixmapSettings {
            x_scale: scale,
            y_scale: scale,
            bg_color: WHITE,
        },
    );
    let width = usize::from(pixmap.width());
    let height = usize::from(pixmap.height());
    ensure!(width > 0 && height > 0, "The page has no area.");
    // An opaque background makes premultiplied and straight alpha equal.
    Ok(egui::ColorImage::from_rgba_premultiplied(
        [width, height],
        pixmap.data_as_u8_slice(),
    ))
}
