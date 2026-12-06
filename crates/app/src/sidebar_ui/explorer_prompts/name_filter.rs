//! The Explorer Names filter request: a background walk that finds the
//! folders that hold a match, so the tree is not limited to the folders it
//! has listed.
use crate::{
    App, Job,
    name_search::{NameHits, NameWalk},
    preferences::ExplorerSearchMode,
};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::Arc,
};

/// The last Names walk asked for, and its answer.
#[derive(Default)]
pub(crate) struct NameFilterState {
    pub(crate) generation: u64,
    /// Folder, query and ignored-file toggle of the last request.
    last: Option<(PathBuf, String, bool)>,
    /// Folders that hold a match, for `last`. `None` while the walk runs
    /// or when it failed: the tree then filters the folders it has listed.
    pub(crate) dirs: Option<Arc<HashSet<PathBuf>>>,
    /// Answer number of `dirs`, so cached tree rows see a new answer.
    pub(crate) answer: u64,
}

impl NameFilterState {
    /// The folders for a tree under `root` filtered by `query`, when the
    /// walk for them has answered.
    pub(crate) fn dirs_for(&self, root: &Path, query: &str) -> Option<Arc<HashSet<PathBuf>>> {
        let (walked, last_query, _) = self.last.as_ref()?;
        (last_query == query && root.starts_with(walked))
            .then(|| self.dirs.clone())
            .flatten()
    }
}

impl App {
    /// Queue a Names walk when the folder, query or ignored-file toggle
    /// changed. A newer request replaces an older one.
    pub(crate) fn refresh_explorer_names(&mut self, cwd: &Path) {
        if self.preferences.explorer_search_mode != ExplorerSearchMode::Names {
            return;
        }
        let show_ignored = self.preferences.show_ignored;
        let last = Some((cwd.to_path_buf(), self.explorer_query.clone(), show_ignored));
        let state = &mut self.explorer_names;
        if state.last == last {
            return;
        }
        state.last = last;
        state.generation = state.generation.wrapping_add(1);
        state.dirs = None;
        state.answer = state.answer.wrapping_add(1);
        if self.explorer_query.is_empty() {
            return;
        }
        let _ = self.jobs.send(Job::NameSearch(NameWalk {
            id: state.generation,
            root: cwd.to_path_buf(),
            query: self.explorer_query.clone(),
            show_ignored,
        }));
    }

    pub(crate) fn handle_name_search(&mut self, id: u64, result: Result<NameHits, String>) {
        let state = &mut self.explorer_names;
        if id != state.generation {
            return;
        }
        // A failed walk (a folder that is not local, for example) keeps
        // the listed-folders filter.
        state.dirs = result.ok().map(|hits| Arc::new(hits.dirs));
        state.answer = state.answer.wrapping_add(1);
    }
}
