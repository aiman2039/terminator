//! Plugin themes: a TOML file with the `[appearance]` keys of
//! `config.toml` (at the top or in an `[appearance]` table), or a Ghostty,
//! kitty or iTerm2 color file read by the Settings import code.
use terminator_core::appearance::{AppearanceConfig, FontPrefs, TerminalColors, ThemeFollow};

/// Read one theme file. `toml` is true for a `.toml` file.
pub(crate) fn parse(text: &str, toml: bool) -> Result<AppearanceConfig, String> {
    let config = if toml {
        parse_toml(text)?
    } else {
        let colors = TerminalColors::parse(text).map_err(|e| e.to_string())?;
        AppearanceConfig::default().with_terminal_colors(&colors)
    };
    config.validate().map_err(|e| e.to_string())?;
    Ok(config)
}

/// The keys an `[appearance]` table may hold.
fn known_keys() -> Vec<String> {
    let mut keys: Vec<String> = toml_edit::ser::to_document(&AppearanceConfig::default())
        .map(|doc| doc.iter().map(|(key, _)| key.to_owned()).collect())
        .unwrap_or_default();
    keys.extend(
        FontPrefs::KEYS
            .iter()
            .chain(&ThemeFollow::KEYS)
            .chain(&[AppearanceConfig::PRIMARY_KEY])
            .map(|key| (*key).to_owned()),
    );
    keys
}

fn parse_toml(text: &str) -> Result<AppearanceConfig, String> {
    let doc = text
        .parse::<toml_edit::DocumentMut>()
        .map_err(|e| e.to_string())?;
    let table = match doc.get("appearance") {
        Some(item) if doc.len() == 1 => {
            item.as_table().ok_or("appearance must be a table")?.clone()
        }
        _ => doc.as_table().clone(),
    };
    let known = known_keys();
    if let Some((key, _)) = table
        .iter()
        .find(|(key, _)| !known.iter().any(|k| k == key))
    {
        return Err(format!("Unknown theme key {key:?}"));
    }
    toml_edit::de::from_str::<AppearanceConfig>(&table.to_string()).map_err(|e| e.to_string())
}
