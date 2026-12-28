//! These read the tables and the sources, and never switch the language: it is one for the whole test process.
use super::*;
use std::{collections::HashMap, fs, path::Path};

fn entries() -> impl Iterator<Item = (&'static str, &'static str)> {
    TABLES.iter().flat_map(|t| t.iter().copied())
}

#[test]
fn one_english_text_has_one_translation() {
    let mut seen = HashMap::new();
    for (en, zh) in entries() {
        if let Some(before) = seen.insert(en, zh) {
            assert_eq!(before, zh, "two translations of {en:?}");
        }
    }
}

#[test]
fn a_translation_keeps_the_places_of_its_english() {
    for (en, zh) in entries() {
        let sorted = |s| {
            let mut places = pieces(s).1;
            places.sort_unstable();
            places.dedup();
            places
        };
        assert_eq!(sorted(en), sorted(zh), "{en:?} -> {zh:?}");
    }
}

fn sources(dir: &Path, out: &mut Vec<String>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            if !path.ends_with("i18n") {
                sources(&path, out);
            }
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(fs::read_to_string(path).unwrap());
        }
    }
}

#[test]
fn every_text_looked_up_has_a_translation() {
    let mut files = Vec::new();
    sources(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
    let call = regex::Regex::new(r#"\b(?:t|tf)\(\s*"((?:[^"\\]|\\.|\\\n)*)""#).unwrap();
    let joined = regex::Regex::new(r"\\\r?\n\s*").unwrap();
    let missing: Vec<String> = files
        .iter()
        .flat_map(|file| call.captures_iter(file))
        .map(|c| joined.replace_all(&c[1], "").replace("\\\"", "\"").replace("\\n", "\n").replace("\\\\", "\\"))
        .filter(|en| !zh().contains_key(en.as_str()))
        .collect();
    assert!(missing.is_empty(), "no Chinese for: {missing:#?}");
}

#[test]
fn values_fill_their_places_in_any_order() {
    let values = ["a".to_owned(), "{0}".to_owned()];
    assert_eq!(fill("{1} then {0}, not {2} or {x}", &values), "{0} then a, not {2} or {x}");
}

#[test]
fn a_written_message_gives_back_its_values() {
    assert_eq!(captures("Could not read {0}. {1}", "Could not read a.json. Denied").unwrap(), ["a.json", "Denied"]);
    assert_eq!(captures("{0} is already installed", "b.basalt is already installed").unwrap(), ["b.basalt"]);
    assert!(captures("Could not read {0}. {1}", "Could not write a.json. Denied").is_none());
    assert!(captures("{0}: {1}", "anything: at all").is_none());
}
