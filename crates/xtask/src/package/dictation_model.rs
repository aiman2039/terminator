//! The dictation speech model for packages. It is downloaded here, at
//! package time, from the official whisper.cpp Hugging Face repository,
//! checked against the SHA-256 pinned below, and copied into the
//! package's `models` folder. The app never downloads it.
use crate::harness::{output, root};
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

/// Keep in step with `crates/app/src/composer/dictation/model.rs`.
pub(super) const MODEL_FILE: &str = "ggml-base.en-q5_1.bin";
const MODEL_URL: &str =
    "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.en-q5_1.bin";
/// SHA-256 of [`MODEL_FILE`] (Git LFS object id upstream).
pub(super) const MODEL_SHA256: &str =
    "4baf70dd0d7c4247ba2b81fafd9c01005ac77c2f9ef064e00dcf195d0e2fdd2f";
/// Set to `1` to package without dictation (no engine, no model).
pub(super) const SKIP_ENV: &str = "TERMINATOR_PACKAGE_NO_DICTATION";

/// True when this package build includes dictation.
pub(super) fn wanted(portable: bool) -> bool {
    !portable && std::env::var_os(SKIP_ENV).is_none_or(|value| value != "1")
}

/// Hex SHA-256 of the file at `path`.
fn sha256(path: &Path) -> Result<String> {
    use std::{fmt::Write as _, io::Read as _};
    let mut file = fs::File::open(path)?;
    let mut hash = Sha256::new();
    let mut chunk = vec![0; 1 << 16];
    loop {
        let read = file.read(&mut chunk)?;
        let Some(part) = chunk.get(..read).filter(|part| !part.is_empty()) else {
            break;
        };
        hash.update(part);
    }
    Ok(hash.finalize().iter().fold(String::new(), |mut hex, byte| {
        let _ = write!(hex, "{byte:02x}");
        hex
    }))
}

/// Fails unless `path` has the pinned hash `expected`.
pub(super) fn verify(path: &Path, expected: &str) -> Result<()> {
    let actual = sha256(path)?;
    ensure!(
        actual == expected,
        "Dictation model {} has SHA-256 {actual}, expected {expected}",
        path.display()
    );
    Ok(())
}

/// The checked model in the build cache (`target/dictation-model`),
/// downloaded when it is missing or does not match the pin.
fn cached() -> Result<PathBuf> {
    let dir = std::env::var_os("CARGO_TARGET_DIR")
        .map_or_else(|| root().join("target"), PathBuf::from)
        .join("dictation-model");
    fs::create_dir_all(&dir)?;
    let model = dir.join(MODEL_FILE);
    if model.is_file() && verify(&model, MODEL_SHA256).is_ok() {
        return Ok(model);
    }
    let partial = dir.join(format!("{MODEL_FILE}.part"));
    let mut curl = Command::new("curl");
    curl.args([
        "--fail",
        "--location",
        "--silent",
        "--show-error",
        "--proto",
        "=https",
    ])
    .arg("--output")
    .arg(&partial)
    .arg(MODEL_URL);
    output(curl).context("Download the dictation model")?;
    if let Err(error) = verify(&partial, MODEL_SHA256) {
        let _ = fs::remove_file(&partial);
        return Err(error);
    }
    fs::rename(&partial, &model)?;
    Ok(model)
}

/// Copies the checked model into `models/` under `destination`.
pub(super) fn install(destination: &Path) -> Result<()> {
    let model = cached()?;
    let models = destination.join("models");
    fs::create_dir_all(&models)?;
    fs::copy(&model, models.join(MODEL_FILE))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_model_with_the_wrong_hash_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(MODEL_FILE);
        fs::write(&file, b"not the model").unwrap();
        let error = verify(&file, MODEL_SHA256).unwrap_err().to_string();
        assert!(error.contains("expected"), "{error}");
        // The hash of the bytes themselves passes.
        let own = sha256(&file).unwrap();
        verify(&file, &own).unwrap();
        assert!(sha256(&dir.path().join("missing.bin")).is_err());
    }

    #[test]
    fn portable_packages_leave_dictation_out() {
        assert!(!wanted(true));
    }

    #[test]
    fn the_pinned_hash_is_lowercase_hex_sha256() {
        assert_eq!(MODEL_SHA256.len(), 64);
        assert!(
            MODEL_SHA256
                .chars()
                .all(|c| matches!(c, '0'..='9' | 'a'..='f'))
        );
    }
}
