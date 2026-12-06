//! Explorer Names filter: the name pattern and the background walk that
//! finds which folders hold a match.
//!
//! The tree filter walks only loaded listings, so without help it can look
//! at a few hundred folders at most. This walk (the `ignore` crate, as in
//! Contents search) runs off the GUI thread over the whole project and
//! returns the folders on the way to each match; the tree then lists only
//! those folders.
use globset::{GlobBuilder, GlobMatcher};
use ignore::WalkBuilder;
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use terminator_core::async_service::CancellationToken;

/// Most matching names one walk keeps.
const MAX_MATCHES: usize = 5000;
/// Most entries one walk reads.
const MAX_ENTRIES: usize = 500_000;
/// Longest time one walk runs.
const MAX_TIME: Duration = Duration::from_secs(5);

/// A Names filter query. Text without `*`, `?` or `[` matches anywhere in
/// the name (`text` is `*text*`); with one of them it is a glob over the
/// whole name (`*.rs`, `main*`). Both ignore case.
#[derive(Clone, Debug)]
pub(crate) enum NamePattern {
    Contains(String),
    Glob(GlobMatcher),
}

impl NamePattern {
    /// `None` for an empty query.
    pub(crate) fn new(query: &str) -> Option<Self> {
        if query.is_empty() {
            return None;
        }
        if query.contains(['*', '?', '[']) {
            let glob = GlobBuilder::new(query)
                .case_insensitive(true)
                .literal_separator(true)
                .build();
            if let Ok(glob) = glob {
                return Some(Self::Glob(glob.compile_matcher()));
            }
        }
        Some(Self::Contains(query.to_lowercase()))
    }

    pub(crate) fn matches(&self, name: &str) -> bool {
        match self {
            Self::Contains(needle) => name.to_lowercase().contains(needle.as_str()),
            Self::Glob(glob) => glob.is_match(name),
        }
    }
}

/// A Names walk request (`Job::NameSearch`); `id` drops stale answers.
#[derive(Clone, Debug)]
pub struct NameWalk {
    pub id: u64,
    pub root: PathBuf,
    pub query: String,
    pub show_ignored: bool,
}

/// Folders that hold a match, `root` included.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NameHits {
    pub dirs: HashSet<PathBuf>,
    /// A limit stopped the walk: some matches may be missing.
    pub truncated: bool,
}

/// Walk `root` for names that match `query`. `show_ignored` turns off the
/// Git ignore rules, as the Explorer's ignored-file toggle does.
pub fn run(
    root: &Path,
    query: &str,
    show_ignored: bool,
    cancel: &CancellationToken,
) -> Result<NameHits, String> {
    let Some(pattern) = NamePattern::new(query) else {
        return Err("Type to filter names".into());
    };
    if !root.is_dir() {
        return Err(format!("{} is not a local folder", root.display()));
    }
    let mut walker = WalkBuilder::new(root);
    walker.hidden(false);
    if show_ignored {
        walker.standard_filters(false);
    }
    walker.filter_entry(|entry| entry.file_name() != ".git");
    let started = Instant::now();
    let mut hits = NameHits::default();
    let mut matches = 0usize;
    for (read, entry) in walker.build().enumerate() {
        if cancel.is_cancelled() {
            return Err("Search cancelled".into());
        }
        if read >= MAX_ENTRIES || matches >= MAX_MATCHES || started.elapsed() > MAX_TIME {
            hits.truncated = true;
            break;
        }
        let Ok(entry) = entry else {
            continue;
        };
        let path = entry.path();
        if path == root || !pattern.matches(&entry.file_name().to_string_lossy()) {
            continue;
        }
        matches = matches.saturating_add(1);
        for dir in path.ancestors().skip(1) {
            if !dir.starts_with(root) || !hits.dirs.insert(dir.to_path_buf()) {
                break;
            }
        }
    }
    Ok(hits)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn touch(root: &Path, name: &str) {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "").unwrap();
    }

    #[test]
    fn plain_text_matches_anywhere_in_the_name_ignoring_case() {
        let pattern = NamePattern::new("game").unwrap();
        assert!(pattern.matches("AiGame.rs"));
        assert!(pattern.matches("game_loop.rs"));
        assert!(!pattern.matches("main.rs"));
    }

    #[test]
    fn wildcards_match_the_whole_name_as_a_glob() {
        let ends = NamePattern::new("*.RS").unwrap();
        assert!(ends.matches("main.rs"));
        assert!(!ends.matches("main.rs.bak"));
        let starts = NamePattern::new("main*").unwrap();
        assert!(starts.matches("main.rs"));
        assert!(!starts.matches("domain.rs"));
        assert!(NamePattern::new("*game*").unwrap().matches("ai_game.rs"));
        assert!(NamePattern::new("").is_none());
    }

    #[test]
    fn walk_finds_matches_past_many_folders_and_skips_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for index in 0..700 {
            touch(root, &format!("art/f{index}/x.png"));
        }
        touch(root, "src/deep/a/b/needle.rs");
        touch(root, "target/needle.rs");
        fs::create_dir(root.join(".git")).unwrap();
        fs::write(root.join(".gitignore"), "target/\n").unwrap();
        let hits = run(root, "needle", false, &CancellationToken::new()).unwrap();
        assert!(!hits.truncated);
        assert!(hits.dirs.contains(root));
        assert!(hits.dirs.contains(&root.join("src/deep/a/b")));
        assert!(!hits.dirs.contains(&root.join("art")));
        assert!(!hits.dirs.contains(&root.join("target")));
        let all = run(root, "needle", true, &CancellationToken::new()).unwrap();
        assert!(all.dirs.contains(&root.join("target")));
    }

    #[test]
    fn walk_refuses_a_folder_that_is_not_local() {
        let missing = Path::new("/no/such/terminator/folder");
        assert!(run(missing, "x", false, &CancellationToken::new()).is_err());
    }
}
