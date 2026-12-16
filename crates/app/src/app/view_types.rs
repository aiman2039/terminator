//! Small value types of the app (split from `types.rs` for the file size limit).
use super::super::*;
use eframe::egui::{self};
use std::{path::PathBuf, time::Instant};

#[derive(Clone, Debug)]
pub(crate) struct HoverPopup {
    pub(crate) session: String,
    pub(crate) key: String,
    pub(crate) target: services::Target,
    pub(crate) rect: egui::Rect,
}

/// Exact source of a view action. File paths identify buffers, not editor views.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PaneSource {
    pub project: String,
    pub group: String,
    pub path: egui_dock::TabPath,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum RenameSurface {
    Workspace,
    Pane,
    Sidebar,
}
pub(crate) struct FileActivation {
    pub(crate) project: Option<String>,
    pub(crate) path: PathBuf,
    pub(crate) staged: Option<bool>,
    pub(crate) action: FileAction,
    pub(crate) at: Instant,
}
pub(crate) struct SpawnDiff {
    pub(crate) cwd: PathBuf,
    pub(crate) path: PathBuf,
    pub(crate) staged: bool,
    pub(crate) native: bool,
}
