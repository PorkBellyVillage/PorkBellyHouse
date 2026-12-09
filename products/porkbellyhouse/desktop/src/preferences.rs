use crate::language::Language;
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub demo_aliases: std::collections::BTreeMap<String, String>,
    pub theme: String,
    pub motion: bool,
    pub language: Language,
    // Earlier previews wrote the enabled default even when only the theme changed.
    #[serde(rename = "auto_expand_first_paired")]
    pub expand_first: bool,
    pub slot_empty: bool,
    pub overview_empty: bool,
    pub empty_slots_by_receiver: std::collections::BTreeMap<String, bool>,
    pub empty_overview_by_receiver: std::collections::BTreeMap<String, bool>,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            demo_aliases: Default::default(),
            theme: "sea-salt".into(),
            motion: true,
            language: Language::default(),
            expand_first: false,
            slot_empty: true,
            overview_empty: false,
            empty_slots_by_receiver: Default::default(),
            empty_overview_by_receiver: Default::default(),
        }
    }
}
pub fn path() -> Option<PathBuf> {
    let root = if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".config")))
    };
    root.map(|p| p.join("PorkBellyHouse").join("appearance.json"))
}
impl Preferences {
    pub fn load(path: Option<&Path>) -> Self {
        path.and_then(|p| fs::read(p).ok())
            .and_then(|v| serde_json::from_slice(&v).ok())
            .unwrap_or_default()
    }
    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
        fs::write(&tmp, serde_json::to_vec(self)?)?;
        fs::rename(tmp, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legacy_preferences_keep_the_appearance_and_gain_slot_defaults() {
        let mut old: Preferences =
            serde_json::from_str(r#"{"theme":"iris","motion":false,"expand_first":true}"#).unwrap();
        assert_eq!(old.theme, "iris");
        assert!(!old.motion);
        assert_eq!(old.language, Language::SimplifiedChinese);
        assert!(!old.expand_first && old.slot_empty && !old.overview_empty);
        old.language = Language::English;
        old.expand_first = true;
        old.slot_empty = false;
        old.overview_empty = true;
        let file = std::env::temp_dir().join(format!("pbh-settings-{}.json", std::process::id()));
        old.save(&file).unwrap();
        old.save(&file).unwrap();
        let read = Preferences::load(Some(&file));
        std::fs::remove_file(file).unwrap();
        assert_eq!(read.language, Language::English);
        assert!(read.expand_first && read.overview_empty && !read.slot_empty && !read.motion);
        assert_eq!(read.theme, "iris");
        let future: Preferences =
            serde_json::from_str(r#"{"language":"de","theme":"voyager"}"#).unwrap();
        assert_eq!(
            (future.language, future.theme.as_str()),
            (Language::SimplifiedChinese, "voyager")
        );
    }
}
