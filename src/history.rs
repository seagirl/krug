use std::path::PathBuf;

use crate::search::Mode;

const MAX_ENTRIES: usize = 100;

#[derive(Default)]
pub struct History {
    dir: Option<PathBuf>,
}

impl History {
    pub fn new(dir: Option<PathBuf>) -> Self {
        Self { dir }
    }

    pub fn default_dir() -> Option<PathBuf> {
        let state = std::env::var_os("XDG_STATE_HOME")
            .map(PathBuf::from)
            .filter(|dir| dir.is_absolute())
            .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".local/state")))?;
        Some(state.join("krug"))
    }

    pub fn file(&self, mode: Mode) -> Option<PathBuf> {
        let name = match mode {
            Mode::Name => "name-history",
            Mode::Content => "content-history",
            Mode::Changes => return None,
        };
        Some(self.dir.as_ref()?.join(name))
    }

    pub fn load(&self, mode: Mode) -> Vec<String> {
        self.file(mode)
            .and_then(|file| std::fs::read_to_string(file).ok())
            .map(|text| text.lines().filter(|line| !line.trim().is_empty()).map(String::from).collect())
            .unwrap_or_default()
    }

    pub fn add(&self, mode: Mode, query: &str) -> std::io::Result<()> {
        let query = query.trim();
        let Some(file) = self.file(mode).filter(|_| !query.is_empty()) else {
            return Ok(());
        };
        let mut entries = self.load(mode);
        entries.retain(|entry| entry != query);
        entries.push(query.to_string());
        let start = entries.len().saturating_sub(MAX_ENTRIES);
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(file, entries[start..].join("\n") + "\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::tests::fixture;

    #[test]
    fn keeps_recent_unique_queries_per_mode() {
        let history = History::new(Some(fixture("history").join("state")));
        assert!(history.load(Mode::Name).is_empty());
        for query in ["app", "ui", " app ", "  "] {
            history.add(Mode::Name, query).unwrap();
        }
        history.add(Mode::Content, "検索 語").unwrap();
        history.add(Mode::Changes, "x").unwrap();
        assert_eq!(history.load(Mode::Name), ["ui", "app"]);
        assert_eq!(history.load(Mode::Content), ["検索 語"]);
        assert!(history.load(Mode::Changes).is_empty());
        for n in 0..MAX_ENTRIES {
            history.add(Mode::Name, &n.to_string()).unwrap();
        }
        let entries = history.load(Mode::Name);
        assert_eq!(entries.len(), MAX_ENTRIES);
        assert_eq!(entries[0], "0");
    }
}
