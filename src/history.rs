use std::path::{Path, PathBuf};

use crate::search::Mode;

const MAX_ENTRIES: usize = 100;
const MAX_RECENT: usize = 300;
const RECENT: &str = "recent-files";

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
            Mode::Changes | Mode::Recent => return None,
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

    fn visited(&self) -> Vec<String> {
        self.dir
            .as_ref()
            .and_then(|dir| std::fs::read_to_string(dir.join(RECENT)).ok())
            .map(|text| text.lines().filter(|line| !line.is_empty()).map(String::from).collect())
            .unwrap_or_default()
    }

    pub fn recent(&self, root: &Path) -> Vec<String> {
        self.visited()
            .iter()
            .rev()
            .filter_map(|path| Path::new(path).strip_prefix(root).ok())
            .filter(|relative| root.join(relative).is_file())
            .map(|relative| relative.to_string_lossy().into_owned())
            .collect()
    }

    pub fn visit(&self, path: &Path) -> std::io::Result<()> {
        let (Some(dir), Some(path)) = (&self.dir, path.to_str()) else {
            return Ok(());
        };
        if path.contains('\n') {
            return Ok(());
        }
        let mut entries = self.visited();
        entries.retain(|entry| entry != path);
        entries.push(path.to_string());
        let start = entries.len().saturating_sub(MAX_RECENT);
        std::fs::create_dir_all(dir)?;
        std::fs::write(dir.join(RECENT), entries[start..].join("\n") + "\n")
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

    #[test]
    fn lists_recent_files_under_the_root_newest_first() {
        let root = fixture("recent");
        let history = History::new(Some(root.join("state")));
        assert!(history.recent(&root).is_empty());
        for name in ["b.txt", "src/main.rs", "A.txt", "b.txt", "missing.txt"] {
            history.visit(&root.join(name)).unwrap();
        }
        history.visit(Path::new("/elsewhere/x.txt")).unwrap();
        assert_eq!(history.recent(&root), ["b.txt", "A.txt", "src/main.rs"]);
        assert_eq!(history.recent(&root.join("src")), ["main.rs"]);
        assert!(History::default().visit(&root.join("b.txt")).is_ok());
    }
}
