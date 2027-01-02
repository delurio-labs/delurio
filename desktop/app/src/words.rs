//! What the app says, in the language the person reads it in: every string is a message of `catalog/en.json` and of
//! `catalog/tr.json`, ICU's syntax as in the graphs' own catalogs, and a key that a flow of the desktop has is written
//! here as it is there. What the checker found, and why it refuses, are the checker's own words, in English.

use std::{
    collections::BTreeMap,
    fmt::Display,
    sync::{
        LazyLock,
        atomic::{AtomicBool, Ordering},
    },
};

use delurio_core::message::{self, Message};
use gpui_kit::SharedString;

/// A language the app speaks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Language {
    /// English.
    #[default]
    English,
    /// Turkish.
    Turkish,
}

impl Language {
    /// The language as BCP 47 names it.
    #[must_use]
    pub fn tag(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::Turkish => "tr",
        }
    }

    /// The one a system set to this locale is spoken to in (`tr-TR`, `tr_TR.UTF-8`).
    #[must_use]
    pub fn of_locale(locale: &str) -> Self {
        let language = locale.split(['-', '_', '.', '@']).next().unwrap_or_default();
        if language.eq_ignore_ascii_case("tr") { Self::Turkish } else { Self::English }
    }

    fn catalog(self) -> &'static BTreeMap<String, Message> {
        static CATALOGS: LazyLock<[BTreeMap<String, Message>; 2]> =
            LazyLock::new(|| [include_str!("../catalog/en.json"), include_str!("../catalog/tr.json")].map(read));
        &CATALOGS[self as usize]
    }
}

fn read(catalog: &str) -> BTreeMap<String, Message> {
    let messages: BTreeMap<String, String> = serde_json::from_str(catalog).unwrap_or_default();
    messages.into_iter().filter_map(|(key, text)| Some((key, message::parse(&text).ok()?))).collect()
}

/// Whether the app speaks Turkish. One for the process, as gpui-kit's own language is.
static IS_TURKISH: AtomicBool = AtomicBool::new(false);

/// The language the app speaks.
#[must_use]
pub fn language() -> Language {
    if IS_TURKISH.load(Ordering::Relaxed) { Language::Turkish } else { Language::English }
}

/// Has the app speak this language from now on. What is on screen is to be drawn again.
pub(crate) fn speak(language: Language) {
    IS_TURKISH.store(language == Language::Turkish, Ordering::Relaxed);
    gpui_kit::component::set_locale(language.tag());
}

/// The words of a message, with these values for its arguments. See [`words!`].
pub(crate) fn text(key: &str, values: &[(&str, &dyn Display)]) -> SharedString {
    text_in(language(), key, values).into()
}

pub(crate) fn text_in(language: Language, key: &str, values: &[(&str, &dyn Display)]) -> String {
    // a test holds every key the code names to both catalogs
    let Some(message) = language.catalog().get(key) else { return key.to_owned() };
    let value = |name: &str| values.iter().find(|(known, _)| *known == name).map(|(_, value)| value.to_string());
    message.format(language.tag(), &value, &|name| format!("{{{name}}}"))
}

/// The words of a message of the catalogs: `words!("Disk.reloaded", file = path)`.
macro_rules! words {
    ($key:literal $(, $name:ident = $value:expr)* $(,)?) => {
        $crate::words::text($key, &[$((stringify!($name), &$value as &dyn std::fmt::Display)),*])
    };
}
pub(crate) use words;

#[cfg(test)]
mod tests {
    use std::{
        collections::{BTreeMap, BTreeSet},
        path::Path,
    };

    use regex::Regex;

    use super::*;

    const BOTH: [Language; 2] = [Language::English, Language::Turkish];

    /// The app's own code, without its tests, by file.
    fn code() -> Vec<(String, String)> {
        let mut folders = vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("src")];
        let mut code = Vec::new();
        while let Some(folder) = folders.pop() {
            for file in std::fs::read_dir(folder).expect("the code is there") {
                let path = file.expect("it can be listed").path();
                if path.is_dir() {
                    folders.push(path);
                    continue;
                }
                // a checkout on Windows may end its lines otherwise
                let text = std::fs::read_to_string(&path).expect("it can be read").replace("\r\n", "\n");
                let text = text.split("#[cfg(test)]\nmod tests").next().unwrap_or_default().to_owned();
                code.push((path.to_string_lossy().into_owned(), text));
            }
        }
        code
    }

    /// Each message the code asks for, and the arguments it gives.
    fn asked() -> BTreeMap<String, BTreeSet<String>> {
        let key = Regex::new(r#"words!\(\s*"([\w.]+)""#).expect("a pattern");
        let argument = Regex::new(r",\s*([a-z]\w*) = ").expect("a pattern");
        let mut asked: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for (_, code) in code() {
            for call in key.captures_iter(&code) {
                let values = &code[call.get(0).map_or(0, |found| found.end())..];
                let mut depth = 1;
                let end = values.find(|c| {
                    depth += i32::from(c == '(') - i32::from(c == ')');
                    depth == 0
                });
                let values = &values[..end.expect("a call ends")];
                let given = argument.captures_iter(values).map(|argument| argument[1].to_owned());
                asked.entry(call[1].to_owned()).or_default().extend(given);
            }
        }
        asked
    }

    #[test]
    fn every_string_is_in_both_catalogs_and_none_is_left_over() {
        let asked = asked();
        assert!(asked.len() > 100, "the code is read: {asked:?}");
        for (language, raw) in
            BOTH.into_iter().zip([include_str!("../catalog/en.json"), include_str!("../catalog/tr.json")])
        {
            let raw: BTreeMap<String, String> = serde_json::from_str(raw).expect("a catalog is an object of strings");
            let keys = |of: &mut dyn Iterator<Item = &String>| of.cloned().collect::<BTreeSet<_>>();
            assert_eq!(keys(&mut raw.keys()), keys(&mut asked.keys()), "{language:?}");
            for (key, text) in &raw {
                let message = message::parse(text).unwrap_or_else(|why| panic!("{language:?} {key}: {why}"));
                let missing: Vec<_> = message
                    .arguments()
                    .into_iter()
                    .map(|(name, _)| name)
                    .filter(|name| !asked[key].contains(*name))
                    .collect();
                assert!(missing.is_empty(), "{language:?} {key} asks for {missing:?}, which the code does not give");
                assert!(!text.trim().is_empty(), "{language:?} {key} says nothing");
            }
        }
    }

    #[test]
    fn no_words_are_written_in_the_code() {
        // what is drawn or read out, given as it is
        let said = Regex::new(
            r#"(?:label|aria_label|accessibility_label|aria_description|child|title|description|tooltip|say)\(\s*(?:format!\(\s*)?"[^"]*[A-Za-z]{2}[^"]*""#,
        )
        .expect("a pattern");
        for (file, code) in code() {
            let found: Vec<_> =
                said.find_iter(&code).map(|found| found.as_str()).filter(|it| !it.contains('{')).collect();
            assert!(found.is_empty(), "{file}: {found:?} is in no catalog");
        }
    }

    #[test]
    fn a_number_and_a_date_are_said_as_the_language_does() {
        let body = |language, count: usize| text_in(language, "Close.body", &[("count", &count)]);
        assert!(body(Language::English, 1).starts_with("1 file has edits"));
        assert!(body(Language::English, 3).starts_with("3 files have edits"));
        assert!(body(Language::Turkish, 3).starts_with("3 dosyada kaydedilmemiş"));
        let at =
            |language| text_in(language, "Date.at", &[("month", &8), ("day", &4), ("year", &2026), ("time", &"09:05")]);
        assert_eq!(BOTH.map(at), ["August 4, 2026, 09:05", "4 Ağustos 2026, 09:05"]);
    }

    #[test]
    fn the_systems_locale_names_a_language() {
        for (locale, language) in [
            ("tr", Language::Turkish),
            ("tr-TR", Language::Turkish),
            ("tr_TR.UTF-8", Language::Turkish),
            ("en-US", Language::English),
            ("trv-TW", Language::English),
            ("C", Language::English),
            ("", Language::English),
        ] {
            assert_eq!(Language::of_locale(locale), language, "{locale}");
        }
    }
}
