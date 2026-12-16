//! `plugin.toml`: the strict plugin manifest.
//!
//! ```toml
//! id = "nord-pack"          # letters, digits, '-' or '_'
//! name = "Nord pack"
//! version = "1.2.0"         # semver
//! terminator_api = "1"
//! description = "Optional"
//!
//! [contributes]
//! themes = ["themes/nord.toml", "themes/nord.conf"]
//! tasks = "tasks.toml"
//! flows = ["flows/review.toml"]
//! layouts = ["layouts/dev.toml"]
//! ```
//!
//! An unknown key, a bad ID or version, or a newer API is an error.
use serde::Deserialize;

/// The plugin API this build reads.
pub const API_VERSION: u32 = 1;
/// Longest plugin ID.
const MAX_ID: usize = 64;

/// Why a manifest is refused.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ManifestError {
    #[error("plugin.toml: {0}")]
    Syntax(String),
    #[error("Plugin ID {0:?} must be 1 to 64 ASCII letters, digits, '-' or '_'")]
    Id(String),
    #[error("Plugin name must not be empty and must be one line")]
    Name,
    #[error("Version {0:?} is not semver (for example 1.0.0)")]
    Version(String),
    #[error("This plugin needs Terminator plugin API {0}; this build reads API {API_VERSION}")]
    NewerApi(u32),
    #[error("terminator_api {0:?} must be \"{API_VERSION}\"")]
    Api(String),
}

/// What a plugin adds: paths relative to its folder.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Contributes {
    /// Appearance TOML files, or Ghostty, kitty or iTerm2 color files.
    #[serde(default)]
    pub themes: Vec<String>,
    /// One task file in the `.terminator/tasks.toml` format.
    #[serde(default)]
    pub tasks: Option<String>,
    /// Flow files in the `.terminator/flows/NAME.toml` format.
    #[serde(default)]
    pub flows: Vec<String>,
    /// Launch layouts in the `.terminator/layout.toml` format.
    #[serde(default)]
    pub layouts: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw {
    id: String,
    name: String,
    version: String,
    terminator_api: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    contributes: Contributes,
}

/// A checked manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    pub id: String,
    pub name: String,
    pub version: semver::Version,
    pub description: Option<String>,
    pub contributes: Contributes,
}

/// A plugin ID: a plain folder name and one safe word.
pub fn plain_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_ID
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
}

impl Manifest {
    /// Read and check `plugin.toml` text.
    pub fn parse(text: &str) -> Result<Self, ManifestError> {
        let raw: Raw =
            toml_edit::de::from_str(text).map_err(|e| ManifestError::Syntax(e.to_string()))?;
        if !plain_id(&raw.id) {
            return Err(ManifestError::Id(raw.id));
        }
        let name = raw.name.trim();
        if name.is_empty() || name.contains(['\n', '\r']) {
            return Err(ManifestError::Name);
        }
        let version = semver::Version::parse(raw.version.trim())
            .map_err(|_| ManifestError::Version(raw.version.clone()))?;
        match raw.terminator_api.trim().parse::<u32>() {
            Ok(API_VERSION) => {}
            Ok(newer) if newer > API_VERSION => return Err(ManifestError::NewerApi(newer)),
            _ => return Err(ManifestError::Api(raw.terminator_api)),
        }
        Ok(Self {
            id: raw.id,
            name: name.to_owned(),
            version,
            description: raw
                .description
                .map(|text| text.trim().to_owned())
                .filter(|text| !text.is_empty()),
            contributes: raw.contributes,
        })
    }
}
