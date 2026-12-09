use regex::Regex;
use rspolib::{pofile, TranslatedEntry};
use std::{
    collections::HashSet,
    error::Error,
    fs,
    path::{Path, PathBuf},
};

type Terms = HashSet<(String, String)>;

// Only the keys used by native views enter the generated catalog. Slint still handles
// message lookup, formatting, plural rules and language invalidation.
fn ui_terms() -> Result<Terms, Box<dyn Error>> {
    let tokens = Regex::new(
        r#"(?x) //[^\n]* | (?s:/\*.*?\*/) | @tr\s*\(\s*(?:"(?P<ctx>[^"]*)"\s*=>\s*)?"(?P<key>(?:\\.|[^"\\])*)" | "(?P<literal>(?:\\.|[^"\\])*)""#,
    )?;
    let mut terms = Terms::new();
    let mut dirs = vec![PathBuf::from("../ui")];
    println!("cargo:rerun-if-changed=../ui");
    while let Some(dir) = dirs.pop() {
        for entry in fs::read_dir(dir)? {
            let file = entry?.path();
            if file.is_dir() {
                dirs.push(file);
            } else if file.extension().and_then(|e| e.to_str()) == Some("slint") {
                let source = fs::read_to_string(&file)?;
                for token in tokens.captures_iter(&source) {
                    if let Some(key) = token.name("key") {
                        terms.insert((
                            token.name("ctx").map_or("", |c| c.as_str()).into(),
                            key.as_str().into(),
                        ));
                    } else if let Some(literal) = token.name("literal") {
                        if literal
                            .as_str()
                            .chars()
                            .any(|c| ('\u{3400}'..='\u{9fff}').contains(&c))
                        {
                            return Err(format!(
                                "{}: mark visible text with @tr: {}",
                                file.display(),
                                literal.as_str()
                            )
                            .into());
                        }
                    }
                }
            }
        }
    }
    Ok(terms)
}

// Theme names also feed the HTML prototype. Expose those same source strings to Slint's
// translation compiler so a new palette needs no hand-written label binding.
fn theme_words(out: &Path, required: &mut Terms) -> Result<(), Box<dyn Error>> {
    #[derive(serde::Deserialize)]
    struct Theme {
        id: String,
        name: String,
    }
    let themes: Vec<Theme> = serde_json::from_slice(&fs::read("../ui/themes.json")?)?;
    let mut source = String::from(
        "export global ThemeWords { public pure function label(id: string) -> string { return ",
    );
    for theme in themes {
        let id = serde_json::to_string(&theme.id)?;
        let name = serde_json::to_string(&theme.name)?;
        source.push_str(&format!(r#"id == {id} ? @tr("workbench" => {name}) : "#));
        required.insert(("workbench".into(), theme.name));
    }
    source.push_str("id; } }");
    fs::write(out.join("theme-words.slint"), source)?;
    Ok(())
}

/// Slint bundles one gettext domain per language. Assemble it from the same catalogs as the C++ apps.
pub fn bundle(out: &Path) -> Result<PathBuf, Box<dyn Error>> {
    let local = Path::new("../i18n");
    let upstream = Path::new("../../../resources/locales");
    let result = out.join("translations");
    let mut required = ui_terms()?;
    theme_words(out, &mut required)?;
    // Rust-built telemetry tables use the same approved desktop catalogs as Slint.
    let mut dict = std::collections::BTreeMap::new();
    for name in ["common.po", "dongle-manager.po"] {
        for e in pofile(upstream.join("zh-Hans").join(name).as_path())?.entries {
            if let Some(text) = e.msgstr.filter(|s| !s.is_empty()) {
                dict.insert(e.msgid, text);
            }
        }
    }
    for e in pofile(local.join("en/LC_MESSAGES/porkbellyhouse.po").as_path())?.entries {
        if let Some(en) = e.msgstr.filter(|s| !s.is_empty()) {
            dict.entry(en).or_insert(e.msgid);
        }
    }
    let mut tool_terms = Vec::new();
    let mut domain_files = Vec::new();
    for entry in fs::read_dir(local.join("zh-Hans"))? {
        let path = entry?.path();
        if path.extension().is_some_and(|ext| ext == "po") {
            domain_files.push(path);
        }
    }
    domain_files.sort();
    for file in domain_files {
        tool_terms.extend(pofile(file.as_path())?.entries);
    }
    for e in tool_terms.iter().cloned() {
        if let Some(text) = e.msgstr.filter(|s| !s.is_empty()) {
            dict.entry(e.msgid).or_insert(text);
        }
    }
    // Extend desktop terminology without changing the existing receiver translations.
    for name in ["installer.po", "overlay.po", "updater.po"] {
        for e in pofile(upstream.join("zh-Hans").join(name).as_path())?.entries {
            if let Some(text) = e.msgstr.filter(|s| !s.is_empty()) {
                dict.entry(e.msgid).or_insert(text);
            }
        }
    }
    fs::write(out.join("receiver-words.json"), serde_json::to_vec(&dict)?)?;
    let english = local.join("en/LC_MESSAGES/porkbellyhouse.po");
    if !english.is_file() {
        return Err(format!("Missing workbench English catalog: {}", english.display()).into());
    }
    let argument = Regex::new(r"\{[0-9]*\}")?;
    let placeholders = |text: &str| {
        let mut values: Vec<_> = argument
            .find_iter(text)
            .map(|m| m.as_str().to_owned())
            .collect();
        values.sort_unstable();
        values
    };
    println!("cargo:rerun-if-changed={}", local.display());
    println!("cargo:rerun-if-changed={}", upstream.display());
    for locale in fs::read_dir(local)? {
        let locale = locale?;
        let supplement = locale.path().join("LC_MESSAGES/porkbellyhouse.po");
        if !supplement.is_file() {
            continue;
        }
        let mut catalog = pofile(supplement.as_path())?;
        let mut keys = HashSet::new();
        catalog.entries.retain(|e| e.translated());
        for entry in &catalog.entries {
            if entry.msgctxt.as_deref() != Some("workbench") {
                return Err(format!(
                    "{}: workbench overrides must use the workbench context",
                    supplement.display()
                )
                .into());
            }
            if !keys.insert((String::from("workbench"), entry.msgid.clone())) {
                return Err(format!(
                    "{}: duplicate message {:?}",
                    supplement.display(),
                    entry.msgid
                )
                .into());
            }
            if placeholders(&entry.msgid)
                != placeholders(entry.msgstr.as_deref().unwrap_or_default())
            {
                return Err(format!(
                    "{}: arguments differ for {:?}",
                    supplement.display(),
                    entry.msgid
                )
                .into());
            }
        }
        for domain in [
            "common",
            "dongle-manager",
            "installer",
            "overlay",
            "updater",
        ] {
            let file = upstream
                .join(locale.file_name())
                .join(format!("{domain}.po"));
            if !file.is_file() {
                continue;
            }
            for mut entry in pofile(file.as_path())?.entries {
                if !entry.translated() {
                    continue;
                }
                // These UI messages each take one argument. Preserve the source wording and
                // translate only the C placeholder to Slint's formatting syntax.
                if matches!(
                    entry.msgid.as_str(),
                    "Slot %d" | "Pairing into slot %d" | "%d s left"
                ) {
                    entry.msgid = entry.msgid.replace("%d", "{}").replace("%s", "{}");
                    entry.msgstr = entry
                        .msgstr
                        .map(|s| s.replace("%d", "{}").replace("%s", "{}"));
                }
                let key = (
                    entry.msgctxt.clone().unwrap_or_default(),
                    entry.msgid.clone(),
                );
                if required.contains(&key) && keys.insert(key) {
                    catalog.entries.push(entry);
                }
            }
        }
        if locale.file_name() == "zh-Hans" {
            for entry in &tool_terms {
                let key = (String::new(), entry.msgid.clone());
                if entry.translated() && required.contains(&key) && keys.insert(key) {
                    if placeholders(&entry.msgid)
                        != placeholders(entry.msgstr.as_deref().unwrap_or_default())
                    {
                        return Err(
                            format!("Invalid format arguments for {:?}", entry.msgid).into()
                        );
                    }
                    catalog.entries.push(entry.clone());
                }
            }
        }
        if locale.file_name() == "en" {
            for (context, id) in required.difference(&keys) {
                if context == "workbench" {
                    return Err(format!("Missing workbench English translation for {id:?}").into());
                }
            }
        }
        if locale.file_name() == "zh-Hans" {
            for (context, id) in required.difference(&keys) {
                if context != "workbench" {
                    return Err(format!(
                        "Missing approved zh-Hans translation for {id:?} (context {context:?})"
                    )
                    .into());
                }
            }
        }
        let dir = result.join(locale.file_name()).join("LC_MESSAGES");
        fs::create_dir_all(&dir)?;
        fs::write(dir.join("porkbellyhouse.po"), catalog.to_string())?;
    }
    Ok(result)
}
