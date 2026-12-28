//! What the app remembers about itself, apart from any server: its language and what closing the window does.
use crate::i18n::Lang;
use anyhow::{Context, Result, bail};
use serde_json::{Value as V, json};
use std::{fs, io, path::Path};

/// The file in the data folder.
pub const FILE: &str = "app.json";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OnClose {
    #[default]
    Ask,
    Tray,
    Quit,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AppPrefs {
    pub language: Lang,
    pub on_close: OnClose,
}

impl AppPrefs {
    /// The saved choices; the defaults before the first save.
    pub fn load(path: &Path) -> Result<Self> {
        let raw = match fs::read(path) {
            Ok(raw) => raw,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e).with_context(|| path.display().to_string()),
        };
        let saved: V = serde_json::from_slice(&raw).with_context(|| path.display().to_string())?;
        let language = match saved["language"].as_str() {
            Some("zh") => Lang::Zh,
            Some("en") => Lang::En,
            other => bail!("{}: unknown language {other:?}", path.display()),
        };
        let on_close = match saved["on_close"].as_str() {
            Some("ask") => OnClose::Ask,
            Some("tray") => OnClose::Tray,
            Some("quit") => OnClose::Quit,
            other => bail!("{}: unknown close choice {other:?}", path.display()),
        };
        Ok(Self { language, on_close })
    }

    pub fn save(self, path: &Path) -> Result<()> {
        let language = match self.language {
            Lang::Zh => "zh",
            Lang::En => "en",
        };
        let on_close = match self.on_close {
            OnClose::Ask => "ask",
            OnClose::Tray => "tray",
            OnClose::Quit => "quit",
        };
        let temporary = path.with_extension("tmp");
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).with_context(|| dir.display().to_string())?;
        }
        fs::write(&temporary, json!({"language": language, "on_close": on_close}).to_string())
            .and_then(|()| fs::rename(&temporary, path))
            .with_context(|| path.display().to_string())
    }
}

/// The language to start in, read before anything is shown. A file that cannot be read is reported by the window.
pub fn language() -> Lang {
    crate::host::profile().and_then(|dir| AppPrefs::load(&dir.join(FILE)).ok()).unwrap_or_default().language
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_in_chinese_and_asks_then_keeps_what_was_picked() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        assert_eq!(AppPrefs::load(&path).unwrap(), AppPrefs { language: Lang::Zh, on_close: OnClose::Ask });
        for on_close in [OnClose::Ask, OnClose::Tray, OnClose::Quit] {
            for language in [Lang::Zh, Lang::En] {
                let picked = AppPrefs { language, on_close };
                picked.save(&path).unwrap();
                assert_eq!(AppPrefs::load(&path).unwrap(), picked);
            }
        }
    }

    #[test]
    fn a_damaged_file_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        fs::write(&path, "{").unwrap();
        assert!(AppPrefs::load(&path).is_err());
        fs::write(&path, r#"{"language":"zh","on_close":"hide"}"#).unwrap();
        assert!(AppPrefs::load(&path).is_err());
    }
}
