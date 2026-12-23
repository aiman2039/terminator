//! One unsent draft per session, in GUI memory: closing the composer keeps
//! its text, opening it again restores it. A sent, pasted or queued prompt
//! leaves no draft, and a removed session drops its draft.
use super::Composer;
use crate::App;

impl App {
    /// The composer for `target` with its draft, if it has one.
    pub(super) fn draft_composer(&mut self, target: String) -> Composer {
        let text = self.composer.drafts.remove(&target).unwrap_or_default();
        Composer {
            caret: text.len(),
            target,
            text,
            fresh: true,
            ..Composer::default()
        }
    }

    /// Keeps the text of a closed composer while its session exists.
    pub(super) fn keep_draft(&mut self, open: Composer) {
        let known = self.state.sessions.iter().any(|s| s.id == open.target);
        if known && !open.text.trim().is_empty() {
            self.composer.drafts.insert(open.target, open.text);
        }
    }

    /// Drops the drafts of removed sessions, so memory stays bounded.
    pub(crate) fn prune_composer_drafts(&mut self) {
        let sessions = &self.state.sessions;
        self.composer
            .drafts
            .retain(|id, _| sessions.iter().any(|s| s.id == *id));
    }
}
