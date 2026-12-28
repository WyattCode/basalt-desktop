//! The language of what Basalt shows. Text is written in English where it is made and looked up here, so English is
//! both the key and the second language. The app starts in Chinese; the library alone stays in English until told.
//! Only words a person reads are looked up: never an id, a protocol value or anything sent to a model or a Manager.

mod zh_app;
mod zh_chat;
mod zh_engine;
mod zh_models;
mod zh_setup;

use std::{
    borrow::Cow,
    collections::HashMap,
    fmt::Display,
    sync::{
        OnceLock,
        atomic::{AtomicU8, Ordering},
    },
};

/// The English text and its Chinese, by area of the app.
const TABLES: [&[(&str, &str)]; 5] =
    [zh_app::TABLE, zh_chat::TABLE, zh_engine::TABLE, zh_models::TABLE, zh_setup::TABLE];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lang {
    #[default]
    Zh,
    En,
}

static LANG: AtomicU8 = AtomicU8::new(Lang::En as u8);

pub fn set(lang: Lang) {
    LANG.store(lang as u8, Ordering::Relaxed);
}

pub fn lang() -> Lang {
    if LANG.load(Ordering::Relaxed) == Lang::Zh as u8 { Lang::Zh } else { Lang::En }
}

fn zh() -> &'static HashMap<&'static str, &'static str> {
    static MAP: OnceLock<HashMap<&str, &str>> = OnceLock::new();
    MAP.get_or_init(|| TABLES.iter().flat_map(|t| t.iter().copied()).collect())
}

/// Fixed text in the current language. Text with no entry stays English.
pub fn t(en: &'static str) -> &'static str {
    match lang() {
        Lang::En => en,
        Lang::Zh => zh().get(en).copied().unwrap_or(en),
    }
}

/// A sentence with values: `{0}`, `{1}`, ... in the English key and in its translation, in any order.
pub fn tf(en: &'static str, args: &[&dyn Display]) -> String {
    let values: Vec<String> = args.iter().map(ToString::to_string).collect();
    fill(t(en), &values)
}

/// A message that arrives already written, from the Manager, the Agent or a library. It is matched against the
/// fixed entries first, then against those with `{0}` places. An unknown message is shown as it came.
pub fn tm(message: &str) -> Cow<'_, str> {
    if lang() == Lang::En {
        return message.into();
    }
    if let Some(found) = zh().get(message) {
        return (*found).into();
    }
    let best = TABLES
        .iter()
        .flat_map(|t| t.iter())
        .filter_map(|&(en, zh)| Some((literal_len(en), captures(en, message)?, zh)))
        .max_by_key(|found| found.0);
    match best {
        Some((_, values, zh)) => fill(zh, &values).into(),
        None => message.into(),
    }
}

fn fill(template: &str, values: &[String]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        rest = &rest[open..];
        match place(rest).and_then(|(index, len)| Some((values.get(index)?, len))) {
            Some((value, len)) => {
                out.push_str(value);
                rest = &rest[len..];
            }
            None => {
                out.push('{');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// The `{n}` at the start of `s`: its number and how long it is.
fn place(s: &str) -> Option<(usize, usize)> {
    let end = s.strip_prefix('{')?.find('}')?;
    Some((s[1..=end].parse().ok()?, end + 2))
}

/// The fixed pieces of a template, and the number of each place between them.
fn pieces(template: &str) -> (Vec<&str>, Vec<usize>) {
    let (mut fixed, mut places) = (Vec::new(), Vec::new());
    let (mut start, mut at) = (0, 0);
    while let Some(open) = template[at..].find('{').map(|i| i + at) {
        match place(&template[open..]) {
            Some((index, len)) => {
                fixed.push(&template[start..open]);
                places.push(index);
                start = open + len;
                at = start;
            }
            None => at = open + 1,
        }
    }
    fixed.push(&template[start..]);
    (fixed, places)
}

fn literal_len(template: &str) -> usize {
    pieces(template).0.iter().map(|p| p.len()).sum()
}

/// The values of `template`'s places when `message` is an instance of it. A template that is mostly places would match
/// anything, so it takes some fixed text to count.
fn captures(template: &str, message: &str) -> Option<Vec<String>> {
    let (fixed, places) = pieces(template);
    if places.is_empty() || literal_len(template) < 8 {
        return None;
    }
    let mut rest = message.strip_prefix(fixed[0])?;
    let mut values = vec![String::new(); places.iter().max()? + 1];
    for (i, &index) in places.iter().enumerate() {
        let next = fixed[i + 1];
        let end = if i + 1 == places.len() {
            rest.len().checked_sub(next.len()).filter(|_| rest.ends_with(next))?
        } else if next.is_empty() {
            return None;
        } else {
            rest.find(next)?
        };
        values[index] = rest.get(..end)?.to_owned();
        rest = &rest[end + next.len()..];
    }
    Some(values)
}

#[cfg(test)]
mod tests;
