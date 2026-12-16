//! Where the speech model is. Release packages bundle it (`cargo xtask
//! package` downloads and checks it at package time); the app never
//! downloads it. Settings → Dictation can name another model file.
use std::path::{Path, PathBuf};

/// The bundled whisper.cpp model file name. The packaging task pins its
/// SHA-256 (`crates/xtask/src/package/dictation_model.rs`).
pub(crate) const MODEL_FILE: &str = "ggml-base.en-q5_1.bin";

/// Places a package puts the model, next to `exe`: the macOS bundle's
/// `Contents/Resources/models`, else `models` beside the executable
/// (Linux tarball, `/usr/lib/PACKAGE`, Windows zip).
#[must_use]
pub(crate) fn bundled_candidates(exe: &Path) -> Vec<PathBuf> {
    let Some(dir) = exe.parent() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if let Some(contents) = dir.parent() {
        out.push(contents.join("Resources/models").join(MODEL_FILE));
    }
    out.push(dir.join("models").join(MODEL_FILE));
    out
}

/// The model to load: the chosen file when set, else the bundled one.
/// A chosen file that is gone is not replaced by the bundled one, so
/// the user sees that their choice is missing.
#[must_use]
pub(crate) fn resolve(chosen: Option<&Path>, exe: Option<&Path>) -> Option<PathBuf> {
    if let Some(chosen) = chosen {
        return chosen.is_file().then(|| chosen.to_path_buf());
    }
    exe.into_iter()
        .flat_map(bundled_candidates)
        .find(|path| path.is_file())
}

/// The model for this process's executable.
#[must_use]
pub(crate) fn current(chosen: Option<&Path>) -> Option<PathBuf> {
    let exe = std::env::current_exe().ok();
    resolve(chosen, exe.as_deref())
}
