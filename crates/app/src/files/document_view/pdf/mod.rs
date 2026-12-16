//! PDF viewer (`DocumentKind::Pdf`, layout v17): read on the file pool,
//! parse and render on the CPU pool, never in a paint callback. Only the
//! visible pages are rendered, each at the current zoom; a newer request
//! or a page that scrolled away cancels its render.
use eframe::egui;
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
};
use terminator_core::async_service::{self, CancellationToken, OperationContext, Policy};

pub mod layout;
pub mod render;
#[cfg(test)]
mod tests;
mod view;

pub use render::Document;

/// Job subsystem of PDF loads and page renders.
pub const SUBSYSTEM: &str = "pdf";
/// Page textures kept per open PDF.
pub const MAX_TEXTURES: usize = 8;
/// Open PDFs kept in memory at once.
const MAX_OPEN: usize = 4;

/// The result of a PDF job, by its generation.
pub enum PdfResult {
    Document(Arc<Document>),
    Page(egui::ColorImage),
}

/// A job that has not answered yet.
struct Pending {
    generation: u64,
    cancel: CancellationToken,
    /// Render scale; 0 for the load.
    scale: f32,
}

struct PageTexture {
    scale: f32,
    texture: egui::TextureHandle,
}

/// One open PDF: the parsed file, its page textures and view state.
pub struct PdfState {
    pub document: Option<Arc<Document>>,
    pub error: Option<String>,
    load: Option<Pending>,
    /// Zoom when `fit_width` is off.
    pub zoom: f32,
    pub fit_width: bool,
    /// Zero-based page at the top of the view.
    pub page: usize,
    /// Page to scroll to on the next paint.
    pub jump: Option<usize>,
    textures: layout::Lru<usize, PageTexture>,
    renders: HashMap<usize, Pending>,
    /// Pages that failed at a scale; not retried at that scale.
    failed: HashMap<usize, (f32, String)>,
}

impl Default for PdfState {
    fn default() -> Self {
        Self {
            document: None,
            error: None,
            load: None,
            zoom: 1.0,
            fit_width: true,
            page: 0,
            jump: None,
            textures: layout::Lru::new(MAX_TEXTURES),
            renders: HashMap::new(),
            failed: HashMap::new(),
        }
    }
}

impl Drop for PdfState {
    fn drop(&mut self) {
        self.cancel_all();
    }
}

impl PdfState {
    pub fn loading(&self) -> bool {
        self.load.is_some()
    }

    fn cancel_all(&mut self) {
        if let Some(load) = self.load.take() {
            load.cancel.cancel();
        }
        for (_, render) in self.renders.drain() {
            render.cancel.cancel();
        }
    }

    /// The texture of `page` and the scale it was rendered at.
    pub fn texture(&mut self, page: usize) -> Option<(egui::TextureId, f32)> {
        self.textures
            .get(&page)
            .map(|entry| (entry.texture.id(), entry.scale))
    }

    pub fn page_error(&self, page: usize) -> Option<&str> {
        self.failed.get(&page).map(|(_, error)| error.as_str())
    }

    /// Whether `page` needs a render at `scale`: no texture, render or
    /// failure is close enough to it.
    fn needs_render(&mut self, page: usize, scale: f32) -> bool {
        let close = |have: f32| layout::close_enough(have, scale);
        !(self
            .textures
            .get(&page)
            .is_some_and(|entry| close(entry.scale))
            || self
                .renders
                .get(&page)
                .is_some_and(|render| close(render.scale))
            || self.failed.get(&page).is_some_and(|(have, _)| close(*have)))
    }

    /// Cancels the renders of pages outside `visible`.
    pub fn keep_renders(&mut self, visible: &HashSet<usize>) {
        self.renders.retain(|page, render| {
            let keep = visible.contains(page);
            if !keep {
                render.cancel.cancel();
            }
            keep
        });
    }
}

/// Open PDFs by path. Like tables, a PDF no pane painted this frame is
/// dropped, and its jobs are cancelled.
#[derive(Default)]
pub struct Pdfs {
    pub entries: HashMap<PathBuf, PdfState>,
    visible: HashSet<PathBuf>,
    generation: u64,
}

impl Pdfs {
    pub fn begin_frame(&mut self) {
        self.visible.clear();
    }

    pub fn mark_visible(&mut self, path: &Path) {
        self.visible.insert(path.into());
    }

    pub fn prune(&mut self) {
        let visible = &self.visible;
        self.entries.retain(|path, _| visible.contains(path));
    }

    pub fn invalidate(&mut self, path: &Path) {
        self.entries.remove(path);
    }

    fn next_generation(&mut self) -> u64 {
        self.generation = self.generation.wrapping_add(1);
        self.generation
    }

    /// The state of `path`, starting its load when needed; `None` when too
    /// many PDFs are open.
    pub fn state(
        &mut self,
        services: &crate::gui_services::Services,
        path: &Path,
        reload: bool,
    ) -> Option<&mut PdfState> {
        if !self.entries.contains_key(path) && self.entries.len() >= MAX_OPEN {
            return None;
        }
        let generation = self.next_generation();
        let state = self.entries.entry(path.into()).or_default();
        if reload {
            state.cancel_all();
            state.document = None;
            state.error = None;
            state.textures.clear();
            state.failed.clear();
        }
        if state.load.is_none() && state.document.is_none() && state.error.is_none() {
            state.load = submit_load(services, path.into(), generation)
                .ok()
                .map(|cancel| Pending {
                    generation,
                    cancel,
                    scale: 0.0,
                });
        }
        Some(state)
    }

    /// Starts a render of `page` at `scale` unless one close enough exists.
    pub fn request_page(
        &mut self,
        services: &crate::gui_services::Services,
        path: &Path,
        (page, scale): (usize, f32),
    ) {
        let generation = self.next_generation();
        let Some(state) = self.entries.get_mut(path) else {
            return;
        };
        let Some(document) = state.document.clone() else {
            return;
        };
        if !state.needs_render(page, scale) {
            return;
        }
        if let Some(old) = state.renders.remove(&page) {
            old.cancel.cancel();
        }
        let input = RenderJob {
            path: path.into(),
            document,
            page,
            scale,
            generation,
        };
        if let Ok(cancel) = submit_render(services, input) {
            state.renders.insert(
                page,
                Pending {
                    generation,
                    cancel,
                    scale,
                },
            );
        }
    }

    /// A job answered. A result whose generation is no longer pending is
    /// stale and dropped.
    pub fn finished(
        &mut self,
        ctx: &egui::Context,
        generation: u64,
        result: Result<PdfResult, String>,
    ) {
        for (path, state) in &mut self.entries {
            if state
                .load
                .as_ref()
                .is_some_and(|load| load.generation == generation)
            {
                state.load = None;
                match result {
                    Ok(PdfResult::Document(document)) => state.document = Some(document),
                    Ok(PdfResult::Page(_)) => {}
                    Err(error) => state.error = Some(error),
                }
                ctx.request_repaint();
                return;
            }
            let page = state
                .renders
                .iter()
                .find(|(_, render)| render.generation == generation)
                .map(|(page, render)| (*page, render.scale));
            let Some((page, scale)) = page else {
                continue;
            };
            state.renders.remove(&page);
            match result {
                Ok(PdfResult::Page(image)) => {
                    let name = format!("pdf:{}#{page}", path.display());
                    let texture = ctx.load_texture(name, image, egui::TextureOptions::LINEAR);
                    state.failed.remove(&page);
                    state.textures.insert(page, PageTexture { scale, texture });
                }
                Ok(PdfResult::Document(_)) => {}
                Err(error) => {
                    state.failed.insert(page, (scale, error));
                }
            }
            ctx.request_repaint();
            return;
        }
    }

    /// A job was cancelled; the next paint asks again when still needed.
    pub fn cancelled(&mut self, generation: u64) {
        for state in self.entries.values_mut() {
            if state
                .load
                .as_ref()
                .is_some_and(|load| load.generation == generation)
            {
                state.load = None;
            }
            state
                .renders
                .retain(|_, render| render.generation != generation);
        }
    }
}

fn context(resource: String, generation: u64) -> OperationContext {
    let mut context = OperationContext::new(SUBSYSTEM, resource, Policy::ReplaceableRead);
    context.generation = generation;
    context
}

/// Read on `fs`, parse on `cpu`.
pub async fn load(
    fs: &async_service::NativePool,
    cpu: &async_service::NativePool,
    path: PathBuf,
    cancel: &CancellationToken,
) -> anyhow::Result<Document> {
    let operation = cancel.clone();
    let bytes = fs
        .run(cancel, move || {
            render::read(&path, render::MAX_READ, &operation)
        })
        .await?;
    cpu.run(cancel, move || render::parse(bytes)).await
}

fn submit_load(
    services: &crate::gui_services::Services,
    path: PathBuf,
    generation: u64,
) -> Result<CancellationToken, async_service::Failure> {
    let cancel = CancellationToken::new();
    let token = cancel.clone();
    let service = services.clone();
    let resource = format!("load:{}", path.display());
    services
        .handle()
        .submit(context(resource, generation), cancel.clone(), async move {
            let result = load(service.fs(), service.cpu(), path, &token)
                .await
                .map(|document| PdfResult::Document(Arc::new(document)))
                .map_err(|error| format!("{error:#}"));
            Ok(vec![crate::Update::Pdf(generation, result)])
        })?;
    Ok(cancel)
}

struct RenderJob {
    path: PathBuf,
    document: Arc<Document>,
    page: usize,
    scale: f32,
    generation: u64,
}

fn submit_render(
    services: &crate::gui_services::Services,
    job: RenderJob,
) -> Result<CancellationToken, async_service::Failure> {
    let cancel = CancellationToken::new();
    let token = cancel.clone();
    let service = services.clone();
    let RenderJob {
        path,
        document,
        page,
        scale,
        generation,
    } = job;
    let resource = format!("page:{page}:{}", path.display());
    services
        .handle()
        .submit(context(resource, generation), cancel.clone(), async move {
            let result = service
                .cpu()
                .run(&token, move || render::render(&document, page, scale))
                .await
                .map(PdfResult::Page)
                .map_err(|error| format!("{error:#}"));
            Ok(vec![crate::Update::Pdf(generation, result)])
        })?;
    Ok(cancel)
}
