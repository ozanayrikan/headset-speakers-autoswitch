//! UI languages. The strings live in `assets/i18n/<code>.json` (flat `"key": "text"` maps, `{name}` placeholders), embedded in
//! the exe. English is the source and the fallback. The page gets the active dictionary injected when it is served; the tray menu
//! reads the same files. The choice ("auto" or a code) is kept in `language.json`; "auto" follows the Windows display language.
use crate::util::{data_file, lk, read_json, write_json, Res};
use serde_json::{json, Map, Value};
use std::sync::{Mutex, OnceLock};

/// Product name, filled into `{app}` placeholders.
pub const APP: &str = "Headset Autoswitch";

/// (code, native name, dictionary). The first entry is the source language.
pub const LOCALES: &[(&str, &str, &str)] = &[
    ("en", "English", include_str!("../assets/i18n/en.json")),
    ("tr", "Türkçe", include_str!("../assets/i18n/tr.json")),
    ("de", "Deutsch", include_str!("../assets/i18n/de.json")),
    ("fr", "Français", include_str!("../assets/i18n/fr.json")),
    ("es", "Español", include_str!("../assets/i18n/es.json")),
    ("pt-BR", "Português (Brasil)", include_str!("../assets/i18n/pt-BR.json")),
    ("it", "Italiano", include_str!("../assets/i18n/it.json")),
    ("nl", "Nederlands", include_str!("../assets/i18n/nl.json")),
    ("pl", "Polski", include_str!("../assets/i18n/pl.json")),
    ("ru", "Русский", include_str!("../assets/i18n/ru.json")),
    ("uk", "Українська", include_str!("../assets/i18n/uk.json")),
    ("ja", "日本語", include_str!("../assets/i18n/ja.json")),
    ("ko", "한국어", include_str!("../assets/i18n/ko.json")),
    ("zh-CN", "简体中文", include_str!("../assets/i18n/zh-CN.json")),
];

static SETTING: Mutex<Option<String>> = Mutex::new(None);
static ON_CHANGE: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

/// Called after the language changes (the tray relabels its menu).
pub fn on_change(f: impl Fn() + Send + Sync + 'static) {
    let _ = ON_CHANGE.set(Box::new(f));
}

/// "auto" or a supported code.
pub fn setting() -> String {
    let mut s = lk(&SETTING);
    s.get_or_insert_with(|| {
        read_json(&data_file("language.json"))
            .and_then(|v| v["lang"].as_str().map(String::from))
            .filter(|l| l == "auto" || find(l).is_some())
            .unwrap_or_else(|| "auto".into())
    })
    .clone()
}

pub fn set(lang: &str) -> Res<Value> {
    if lang != "auto" && find(lang).is_none() {
        return Err("invalid input".into());
    }
    write_json(&data_file("language.json"), &json!({ "lang": lang }))?;
    *lk(&SETTING) = Some(lang.to_string());
    if let Some(f) = ON_CHANGE.get() {
        f();
    }
    Ok(json!({ "lang": active() }))
}

/// The language in use: the setting, or for "auto" the first Windows display language we support, else English.
pub fn active() -> &'static str {
    let s = setting();
    if s != "auto" {
        if let Some((code, _, _)) = find(&s) {
            return code;
        }
    }
    system_languages().iter().find_map(|t| resolve(t)).unwrap_or("en")
}

fn find(code: &str) -> Option<&'static (&'static str, &'static str, &'static str)> {
    LOCALES.iter().find(|(c, _, _)| c.eq_ignore_ascii_case(code))
}

/// BCP 47 tag ("tr-TR", "pt-PT", "zh-Hant-TW") -> supported code. Traditional Chinese is not mapped to Simplified.
fn resolve(tag: &str) -> Option<&'static str> {
    if let Some((c, _, _)) = find(tag) {
        return Some(c);
    }
    let t = tag.to_ascii_lowercase();
    let primary = t.split(['-', '_']).next().unwrap_or("");
    match primary {
        "zh" if t.contains("hant") || t.ends_with("-tw") || t.ends_with("-hk") || t.ends_with("-mo") => None,
        "zh" => Some("zh-CN"),
        "pt" => Some("pt-BR"),
        _ => LOCALES.iter().map(|(c, _, _)| *c).find(|c| c.eq_ignore_ascii_case(primary)),
    }
}

/// The user's Windows display languages, most preferred first.
fn system_languages() -> Vec<String> {
    use windows::core::PWSTR;
    use windows::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};
    let (mut n, mut len) = (0u32, 0u32);
    unsafe {
        if GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut n, None, &mut len).is_err() || len == 0 {
            return vec![];
        }
        let mut buf = vec![0u16; len as usize];
        if GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut n, Some(PWSTR(buf.as_mut_ptr())), &mut len).is_err() {
            return vec![];
        }
        // double-NUL-terminated list
        buf.split(|&c| c == 0).filter(|s| !s.is_empty()).map(String::from_utf16_lossy).collect()
    }
}

fn dict(code: &str) -> Map<String, Value> {
    let raw = find(code).map(|l| l.2).unwrap_or(LOCALES[0].2);
    serde_json::from_str(raw).unwrap_or_default()
}

/// A string for native UI (tray), with `{app}` filled in.
pub fn tr(key: &str) -> String {
    let text = dict(active()).get(key).or(dict("en").get(key)).and_then(Value::as_str).map(String::from);
    text.unwrap_or_else(|| key.to_string()).replace("{app}", APP)
}

/// Script placed into the page: the active and English dictionaries plus the language list (for the picker).
pub fn boot_script() -> String {
    let lang = active();
    let langs: Vec<Value> = LOCALES.iter().map(|(c, n, _)| json!([c, n])).collect();
    let l = json!(lang);
    let script = format!(
        "window.L={{app:{},lang:{l},setting:{},langs:{},dict:{},en:{}}};document.documentElement.lang={l};",
        json!(APP),
        json!(setting()),
        Value::Array(langs),
        find(lang).map(|x| x.2).unwrap_or(LOCALES[0].2),
        LOCALES[0].2
    );
    script.replace("</", "<\\/")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn placeholders(s: &str) -> BTreeSet<String> {
        s.split('{').skip(1).filter_map(|p| p.split_once('}').map(|(n, _)| n.to_string())).collect()
    }

    #[test]
    fn every_locale_matches_english() {
        let en = dict("en");
        assert!(!en.is_empty(), "en.json must parse");
        for (code, _, raw) in LOCALES {
            let d: Map<String, Value> = serde_json::from_str(raw).unwrap_or_else(|e| panic!("{code}.json: {e}"));
            for (k, v) in &en {
                let t = d.get(k).and_then(Value::as_str).unwrap_or_else(|| panic!("{code}.json lacks {k}"));
                assert_eq!(placeholders(t), placeholders(v.as_str().unwrap()), "{code}.json {k}: placeholders differ");
                assert!(!t.contains('<') && !t.trim().is_empty(), "{code}.json {k}: empty or contains '<'");
            }
            for k in d.keys() {
                assert!(en.contains_key(k), "{code}.json has unknown key {k}");
            }
        }
    }

    #[test]
    fn resolves_system_tags() {
        assert_eq!(resolve("tr-TR"), Some("tr"));
        assert_eq!(resolve("pt-PT"), Some("pt-BR"));
        assert_eq!(resolve("zh-Hans-CN"), Some("zh-CN"));
        assert_eq!(resolve("zh-TW"), None);
        assert_eq!(resolve("en-GB"), Some("en"));
        assert_eq!(resolve("sv-SE"), None);
    }
}
