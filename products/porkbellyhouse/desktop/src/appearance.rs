use crate::Palette;
use serde::Deserialize;
use slint::Color;
use std::collections::BTreeMap;

#[derive(Deserialize)]
struct Entry {
    id: String,
    mode: String,
    #[serde(default)]
    scene: String,
    colors: BTreeMap<String, String>,
}
pub fn themes() -> Vec<Palette> {
    let entries: Vec<Entry> =
        serde_json::from_str(include_str!("../../ui/themes.json")).expect("valid theme catalog");
    entries
        .into_iter()
        .map(|entry| {
            let c = |key: &str| {
                let rgb = u32::from_str_radix(entry.colors[key].trim_start_matches('#'), 16)
                    .expect("six-digit RGB");
                Color::from_argb_encoded(0xff000000 | rgb)
            };
            Palette {
                id: entry.id.into(),
                scene: entry.scene.into(),
                dark: entry.mode == "dark",
                bg: c("bg"),
                rail: c("rail"),
                well: c(if entry.colors.contains_key("well") { "well" } else { "rail" }),
                panel: c("panel"),
                text: c("text"),
                muted: c("muted"),
                soft: c("soft"),
                line: c("line"),
                accent: c("accent"),
                selected: c("selected"),
                online: c("online"),
                one: c("one"),
                two: c("two"),
                danger: c("danger"),
                hero: c("hero"),
                hero_end: c("hero-end"),
                hero_ink: c("hero-ink"),
            }
        })
        .collect()
}
#[cfg(windows)]
pub fn reduced_motion() -> bool {
    #[link(name = "user32")]
    extern "system" {
        fn SystemParametersInfoW(
            action: u32,
            param: u32,
            data: *mut std::ffi::c_void,
            flags: u32,
        ) -> i32;
    }
    let mut enabled = 1i32;
    // SPI_GETCLIENTAREAANIMATION writes a Win32 BOOL into a caller-owned buffer.
    let ok = unsafe { SystemParametersInfoW(0x1042, 0, (&mut enabled as *mut i32).cast(), 0) };
    ok != 0 && enabled == 0
}
#[cfg(not(windows))]
pub fn reduced_motion() -> bool {
    std::env::var_os("GTK_ANIMATIONS").is_some_and(|v| v == "0")
}

#[cfg(test)]
mod tests {
    #[test]
    fn registered_themes_include_voyager() {
        let themes = super::themes();
        assert_eq!(themes.len(), 6);
        assert_eq!(themes[1].id, "voyager");
    }
}
