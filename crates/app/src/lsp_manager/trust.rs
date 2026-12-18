//! Project trust. Projects are trusted automatically, so language servers,
//! tasks, launch layouts, flows and plugins never wait for a trust answer.
//! The API stays for saved preferences from older builds.
use super::*;

impl LspManager {
    /// Older builds saved answers per root; they no longer gate anything.
    pub fn set_trust_decisions(&mut self, _decisions: &HashMap<PathBuf, bool>) {}

    /// Trust answers are no longer stored; every root stays trusted.
    pub fn set_trust(&mut self, _root: &Path, _trusted: bool) {}

    /// Every folder is trusted.
    #[must_use]
    pub fn trust_answer(&self, _root: &Path) -> Option<bool> {
        Some(true)
    }

    /// No buffer asks for a trust answer.
    #[cfg(test)]
    #[must_use]
    pub fn trust_request_for(&self, _path: &Path) -> Option<&Path> {
        None
    }

    /// Every root is trusted.
    pub(super) fn root_trusted(&mut self, _root: &Path) -> bool {
        true
    }

    /// No buffer shows a trust note.
    pub(super) fn trust_note(&self, _root: &Path) -> Option<String> {
        None
    }

    /// Test managers and the app trust everywhere.
    #[cfg(test)]
    pub(super) fn trusting() -> Self {
        Self::new()
    }
}
