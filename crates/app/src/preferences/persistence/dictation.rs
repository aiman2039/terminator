use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Settings → Dictation: a model file that replaces the bundled one, and
/// the spoken language (`en` for the bundled English model).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DictationPrefs {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<PathBuf>,
    pub language: String,
}

impl Default for DictationPrefs {
    fn default() -> Self {
        Self {
            model: None,
            language: "en".into(),
        }
    }
}
