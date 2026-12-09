use crate::MenuChoice;
use serde::{Deserialize, Serialize};
use slint::{ModelRc, VecModel};
use std::{collections::BTreeMap, rc::Rc, sync::OnceLock};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Language {
    #[serde(rename = "en")]
    English,
    #[default]
    #[serde(rename = "zh-Hans", other)]
    SimplifiedChinese,
}

impl Language {
    pub const SUPPORTED: [Self; 2] = [Self::SimplifiedChinese, Self::English];

    pub fn code(self) -> &'static str {
        match self {
            Self::SimplifiedChinese => "zh-Hans",
            Self::English => "en",
        }
    }
    pub fn text(self, key: &str) -> String {
        static WORDS: OnceLock<BTreeMap<String, String>> = OnceLock::new();
        if self == Self::English {
            return key.to_owned();
        }
        WORDS
            .get_or_init(|| {
                serde_json::from_str(include_str!(concat!(
                    env!("OUT_DIR"),
                    "/receiver-words.json"
                )))
                .expect("compiled catalog")
            })
            .get(key)
            .cloned()
            .unwrap_or_else(|| key.to_owned())
    }
    pub fn native_name(self) -> &'static str {
        match self {
            Self::SimplifiedChinese => "简体中文",
            Self::English => "English",
        }
    }
    pub fn choices() -> ModelRc<MenuChoice> {
        Rc::new(VecModel::from(
            Self::SUPPORTED
                .iter()
                .enumerate()
                .map(|(i, l)| MenuChoice {
                    value: i as i32,
                    label: l.native_name().into(),
                })
                .collect::<Vec<_>>(),
        ))
        .into()
    }
    pub fn apply(self, ui: &crate::Workbench) -> Result<(), slint::SelectBundledTranslationError> {
        slint::select_bundled_translation(self.code())?;
        let i = Self::SUPPORTED
            .iter()
            .position(|&l| l == self)
            .expect("registered language");
        ui.set_language_index(i as i32);
        Ok(())
    }
}
