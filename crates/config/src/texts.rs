//! The port's own words in its menus, its messages and its launcher, in the languages the game's texts come in.
//!
//! Whoever writes something writes it in English and passes it through `say`; what has no entry stays English. All of it is short, and none of it has a colon or a
//! semicolon, in any language (the owner, 2026-12-24). `words/en.txt` has every text, a line each; the other files have the English one, a tab, and theirs. `{}`
//! stands for what changes in it. (Whatever the owner's First Light port shows too is worded as there, in every language: `crates/config/src/words`.)

use std::collections::HashMap;
use std::sync::OnceLock;

/// The languages, by the engine's names for them, and their texts (none: English).
pub const LANGUAGES: [(&str, &str); 22] = [
    ("english", ""),
    ("french", include_str!("words/fr.txt")),
    ("spanish", include_str!("words/es.txt")),
    ("portuguese", include_str!("words/pt.txt")),
    ("german", include_str!("words/de.txt")),
    ("italian", include_str!("words/it.txt")),
    ("dutch", include_str!("words/nl.txt")),
    ("polish", include_str!("words/pl.txt")),
    ("russian", include_str!("words/ru.txt")),
    ("danish", include_str!("words/da.txt")),
    ("norwegian", include_str!("words/no.txt")),
    ("swedish", include_str!("words/sv.txt")),
    ("finnish", include_str!("words/fi.txt")),
    ("turkish", include_str!("words/tr.txt")),
    ("japanese", include_str!("words/ja.txt")),
    ("korean", include_str!("words/ko.txt")),
    ("chinese", include_str!("words/zh-TW.txt")),
    ("chinese_s", include_str!("words/zh-CN.txt")),
    ("latino", include_str!("words/es-419.txt")),
    ("brazilian", include_str!("words/pt-BR.txt")),
    ("quebecois", include_str!("words/fr.txt")),
    ("british", ""),
];
/// What a player reads as each one's name: in its own words.
pub fn called(name: &str) -> Option<&'static str> {
    Some(match name {
        "english" => "English",
        "british" => "English (UK)",
        "french" => "Français",
        "quebecois" => "Français (Canada)",
        "spanish" => "Español (España)",
        "latino" => "Español (Latinoamérica)",
        "portuguese" => "Português (Portugal)",
        "brazilian" => "Português (Brasil)",
        "german" => "Deutsch",
        "italian" => "Italiano",
        "dutch" => "Nederlands",
        "polish" => "Polski",
        "russian" => "Русский",
        "danish" => "Dansk",
        "norwegian" => "Norsk",
        "swedish" => "Svenska",
        "finnish" => "Suomi",
        "turkish" => "Türkçe",
        "japanese" => "日本語",
        "korean" => "한국어",
        "chinese" => "繁體中文",
        "chinese_s" => "简体中文",
        _ => return None,
    })
}
/// Which of them has this name.
pub fn number(name: &str) -> Option<usize> {
    LANGUAGES.iter().position(|l| l.0 == name)
}
/// Whether a language is written with letters no font of ours has.
pub fn of_the_east(name: &str) -> bool {
    matches!(name, "japanese" | "korean" | "chinese" | "chinese_s")
}
/// The language of our texts now, by its name.
pub fn now() -> &'static str {
    LANGUAGES[language()].0
}
/// All letters our texts in it need, each once, with those of numbers and names.
pub fn letters() -> std::collections::BTreeSet<char> {
    let plain = (' '..='~').chain('\u{a0}'..='\u{ff}');
    LANGUAGES[language()].1.chars().filter(|c| !c.is_control()).chain(plain).collect()
}
/// Which of them a system's language is ("de", "pt-BR", "zh_Hant_TW"), if one.
pub fn of_system(language: &str) -> Option<usize> {
    let mut w = language.split(['-', '_']).map(str::to_ascii_lowercase);
    let first = w.next()?;
    let more: Vec<String> = w.collect();
    let is = |l: &[&str]| more.iter().any(|m| l.contains(&m.as_str()));
    number(match first.as_str() {
        "en" if is(&["gb", "ie", "au", "nz"]) => "british",
        "en" => "english",
        "fr" if is(&["ca"]) => "quebecois",
        "fr" => "french",
        "es" if is(&["es"]) || more.is_empty() => "spanish",
        "es" => "latino",
        "pt" if is(&["br"]) => "brazilian",
        "pt" => "portuguese",
        "de" => "german",
        "it" => "italian",
        "nl" => "dutch",
        "pl" => "polish",
        "ru" => "russian",
        "da" => "danish",
        "nb" | "no" | "nn" => "norwegian",
        "sv" => "swedish",
        "fi" => "finnish",
        "tr" => "turkish",
        "ja" => "japanese",
        "ko" => "korean",
        // (Written the old way in Taiwan, Hong Kong and Macau.)
        "zh" if is(&["cn", "sg", "hans"]) || more.is_empty() => "chinese_s",
        "zh" => "chinese",
        _ => return None,
    })
}
fn words(of: usize) -> &'static HashMap<&'static str, &'static str> {
    static ALL: [OnceLock<HashMap<&'static str, &'static str>>; LANGUAGES.len()] = [const { OnceLock::new() }; LANGUAGES.len()];
    ALL[of].get_or_init(|| LANGUAGES[of].1.lines().filter_map(|l| l.split_once('\t')).collect())
}

/// Which language the player reads: whoever knows says so.
static LANGUAGE: OnceLock<fn() -> usize> = OnceLock::new();
fn language() -> usize {
    LANGUAGE.get().map_or(0, |f| f()).min(LANGUAGES.len() - 1)
}
/// (Its number in `LANGUAGES`.)
pub fn read_in(which: fn() -> usize) {
    let _ = LANGUAGE.set(which);
}
/// A text of the port's in the player's language.
pub fn say(english: &str) -> &str {
    match language() {
        0 => english,
        l => words(l).get(english).copied().unwrap_or(english),
    }
}
/// What a text of ours in the player's language is in English (itself, if it isn't one of ours).
pub fn in_english(text: &str) -> &str {
    words(language()).iter().find(|w| *w.1 == text).map_or(text, |w| w.0)
}
/// The same with something put in for each `{}`, one after the other.
pub fn fill(english: &str, with: &[&str]) -> String {
    let mut parts = say(english).split("{}");
    let mut out = parts.next().unwrap_or_default().to_string();
    for (i, p) in parts.enumerate() {
        out += with.get(i).copied().unwrap_or_default();
        out += p;
    }
    out
}
/// In capitals, as the player's language has them. (Turkish has an i with its dot and one without.)
pub fn upper(text: &str) -> String {
    if LANGUAGES[language()].0 == "turkish" { text.replace('i', "\u{130}").to_uppercase() } else { text.to_uppercase() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn known() -> HashSet<&'static str> {
        include_str!("words/en.txt").lines().filter(|l| !l.is_empty() && !l.starts_with('#')).collect()
    }
    /// What every player knows by its English name (the owner, 2026-12-28; docs/WORDS.md).
    const STAYS: [&str; 18] = [
        "Frames In Between", "Upscaling", "Render Scale", "V-Sync", "Low Latency", "Ray-Traced", "Ray Tracing", "Anti-Aliasing", "HDR", "HUD", "Overlay", "Shader", "FPS", "DLSS", "FSR", "XeSS", "Native AA",
        "Ultra Performance",
    ];
    fn plain(t: &str) -> String {
        t.to_lowercase().replace('-', " ")
    }
    /// The owner's wishes (2026-12-24): every language has every text, short, without a colon or a semicolon.
    #[test]
    fn every_language_has_every_text_and_none_has_a_colon() {
        let (known, mut bad) = (known(), Vec::new());
        let ends = |t: &str| t.ends_with(['.', '?', '!', '。', '？', '！']);
        // (Signs twice as wide count twice.)
        let long = |t: &str| t.chars().map(|c| 1 + (c >= '\u{1100}') as usize).sum::<usize>();
        for (name, file) in LANGUAGES.iter().filter(|l| !l.1.is_empty()) {
            let mut seen = HashSet::new();
            for l in file.lines() {
                let Some((from, to)) = l.split_once('\t') else { bad.push(format!("{name}, no tab, {l}")); continue };
                let gaps = |t: &str| t.matches("{}").count();
                // (A sentence is one in every language, and as many things are put into it. A word cut short ends with a dot in some. In the East menus go without.)
                let without = of_the_east(name);
                if !known.contains(from) || !seen.insert(from) || to.trim() != to || to.is_empty() || gaps(from) != gaps(to) || ends(from) != ends(to) && long(to) > 8 && !without && !from.ends_with("{}") {
                    bad.push(format!("{name}, {from} / {to}"));
                }
                if [from, to].iter().any(|t| t.contains([':', ';', '\u{ff1a}', '\u{ff1b}'])) {
                    bad.push(format!("{name}, a colon or a semicolon in {to}"));
                }
                if let Some(t) = STAYS.iter().find(|t| plain(from).contains(&plain(t)) && !plain(to).contains(&plain(t).replace("traced", "trac").replace("tracing", "trac"))) {
                    bad.push(format!("{name}, {t} stays English, {from} / {to}"));
                }
                if long(to) > if ends(from) || from.contains("{}") { 100 } else { 40 } {
                    bad.push(format!("{name}, too long ({}), {to}", long(to)));
                }
            }
            bad.extend(known.iter().filter(|k| !seen.contains(**k)).map(|k| format!("{name}, missing, {k}")));
        }
        assert!(bad.is_empty(), "{} faults\n{}", bad.len(), bad.iter().take(60).cloned().collect::<Vec<_>>().join("\n"));
    }
    #[test]
    fn a_systems_language_by_its_country() {
        let of = |l: &str| of_system(l).map(|n| LANGUAGES[n].0);
        assert_eq!([of("de-AT"), of("pt-BR"), of("pt_PT.UTF-8"), of("es-MX"), of("es-ES"), of("es")], [Some("german"), Some("brazilian"), Some("portuguese"), Some("latino"), Some("spanish"), Some("spanish")]);
        assert_eq!([of("zh_Hant_TW"), of("zh-HK"), of("zh-CN"), of("zh"), of("en-GB"), of("fr-CA"), of("nb-NO"), of("xx")], [Some("chinese"), Some("chinese"), Some("chinese_s"), Some("chinese_s"), Some("british"), Some("quebecois"), Some("norwegian"), None]);
        assert!(LANGUAGES[0].0 == "english" && LANGUAGES.iter().all(|l| called(l.0).is_some()));
    }
    /// What the settings, the pages, the controls and the ends of a run say, and what the two programs pass through `say`, `fill` and the like, is on the list.
    #[test]
    fn everything_that_is_said_is_on_the_list() {
        let (known, mut bad) = (known(), Vec::new());
        // (Two stand in the file alone, which is English.)
        let settings = crate::list::all().iter().filter(|s| !crate::list::HIDDEN.contains(&s.key)).flat_map(|s| [s.label, s.help]);
        let pages = crate::list::PAGES.iter().flat_map(|p| [p.name, p.help]).chain([crate::list::BINDINGS.0, crate::list::BINDINGS.1]);
        for t in settings.chain(pages).chain((0..=u8::MAX).filter_map(|c| crate::exit::said(c as u32))).filter(|t| !t.is_empty()) {
            if !known.contains(t) {
                bad.push(t.to_string());
            }
        }
        let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        for dir in ["config/src", "iss/src", "launcher/src"] {
            for f in std::fs::read_dir(crates.join(dir)).unwrap().flatten().filter(|f| f.path().extension().is_some_and(|e| e == "rs")) {
                let text = std::fs::read_to_string(f.path()).unwrap();
                let text = text.split("#[cfg(test)]").next().unwrap();
                for call in ["say(\"", "fill(\"", "words(\"", ".t(\"", "heading(\"", "note(\"", "wrong(\""] {
                    for (at, _) in text.match_indices(call) {
                        // (Not a longer name that ends so.)
                        if !call.starts_with('.') && text[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_') {
                            continue;
                        }
                        let t = text[at + call.len()..].split('"').next().unwrap();
                        if !t.is_empty() && !known.contains(t) {
                            bad.push(format!("{} says {t}", f.file_name().to_string_lossy()));
                        }
                    }
                }
            }
        }
        // (The hints below the game's pages stand beside their button.)
        let pages = std::fs::read_to_string(crates.join("iss/src/pages.rs")).unwrap();
        for (at, _) in pages.match_indices("(button::").chain(pages.match_indices("(crate::pads::confirm(), \"")).chain(pages.match_indices("(crate::pads::back(), \"")) {
            let t = pages[at..].split('"').nth(1).filter(|t| t.starts_with(char::is_uppercase) && t.len() < 40).unwrap_or_default();
            if !t.is_empty() && !known.contains(t) {
                bad.push(format!("pages.rs has {t}"));
            }
        }
        // (The launcher's pages hand names on from one to the other: whatever is written there with a capital is for the player.)
        let app = std::fs::read_to_string(crates.join("launcher/src/app.rs")).unwrap();
        for l in app.lines().filter(|l| !l.trim_start().starts_with("//")) {
            for t in l.split('"').skip(1).step_by(2).filter(|t| t.starts_with(char::is_uppercase) && !known.contains(t)) {
                bad.push(format!("app.rs has {t}"));
            }
        }
        bad.sort();
        bad.dedup();
        assert!(bad.is_empty(), "{} not on the list\n{}", bad.len(), bad.join("\n"));
    }
}
