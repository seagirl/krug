use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use crate::history::History;
use crate::list::ListView;

const DEBOUNCE: Duration = Duration::from_millis(200);
const MAX_HITS: usize = 2000;
const MIN_CONTENT_QUERY: usize = 2;
const MAX_TEXT: usize = 200;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    Name,
    Content,
    Changes,
    Recent,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub relative: String,
    pub line: Option<usize>,
    pub text: String,
}

pub enum SearchEvent {
    Files(Result<Vec<String>, String>),
    Content(u64, Result<Vec<Hit>, String>),
}

pub struct Recall {
    pub entries: Vec<String>,
    pub view: ListView,
}

pub struct Search {
    root: PathBuf,
    tx: Sender<SearchEvent>,
    pub mode: Mode,
    pub query: String,
    pub hits: Vec<Hit>,
    pub view: ListView,
    pub busy: bool,
    pub error: Option<String>,
    pub history: History,
    pub recall: Option<Recall>,
    remembered: Option<(Mode, String)>,
    files: Vec<String>,
    changes: Vec<String>,
    recent: Vec<String>,
    generation: u64,
    deadline: Option<Instant>,
}

impl Search {
    pub fn new(root: PathBuf, tx: Sender<SearchEvent>) -> Self {
        Self {
            root,
            tx,
            mode: Mode::Name,
            query: String::new(),
            hits: Vec::new(),
            view: ListView::default(),
            busy: false,
            error: None,
            history: History::default(),
            recall: None,
            remembered: None,
            files: Vec::new(),
            changes: Vec::new(),
            recent: Vec::new(),
            generation: 0,
            deadline: None,
        }
    }

    pub fn open(&mut self, mode: Mode) {
        if self.mode != mode {
            self.mode = mode;
            self.query.clear();
            self.hits.clear();
            self.view.reset();
            self.busy = false;
            self.deadline = None;
            self.generation += 1;
        }
        self.error = None;
        self.recall = None;
        if mode == Mode::Name {
            let root = self.root.clone();
            let tx = self.tx.clone();
            std::thread::spawn(move || {
                let _ = tx.send(SearchEvent::Files(list_files(&root)));
            });
        }
        if mode == Mode::Recent {
            self.recent = self.history.recent(&self.root);
        }
        self.filter();
        if mode == Mode::Recent {
            self.view.reset();
            self.view.cursor = usize::from(self.query.is_empty() && self.hits.len() > 1);
        }
    }

    pub fn visit(&mut self, path: &Path) {
        if !path.starts_with(&self.root) {
            return;
        }
        if let Err(error) = self.history.visit(path) {
            self.error = Some(format!("開いたファイルの記録を保存できません: {error}"));
        }
    }

    pub fn set_changes(&mut self, changes: Vec<String>) {
        self.changes = changes;
        if self.mode == Mode::Changes {
            let selected = self.selected().map(|hit| hit.relative.clone());
            self.filter();
            let index = self.hits.iter().position(|hit| Some(&hit.relative) == selected.as_ref());
            if let Some(index) = index {
                self.view.cursor = index;
            }
        }
    }

    pub fn push(&mut self, c: char) {
        self.query.push(c);
        self.changed();
    }

    pub fn pop(&mut self) {
        if self.query.pop().is_some() {
            self.changed();
        }
    }

    pub fn clear(&mut self) {
        self.remember();
        if !self.query.is_empty() {
            self.query.clear();
            self.changed();
        }
    }

    pub fn remember(&mut self) {
        let current = Some((self.mode, self.query.clone()));
        if self.busy || self.hits.is_empty() || self.remembered == current {
            return;
        }
        self.remembered = current;
        if let Err(error) = self.history.add(self.mode, &self.query) {
            self.error = Some(format!("検索履歴を保存できません: {error}"));
        }
    }

    pub fn start_recall(&mut self, height: usize) -> bool {
        self.remember();
        let mut entries = self.history.load(self.mode);
        entries.retain(|entry| *entry != self.query);
        if entries.is_empty() {
            return false;
        }
        let mut view = ListView::default();
        view.move_to(entries.len() - 1, entries.len(), height);
        self.recall = Some(Recall { entries, view });
        true
    }

    pub fn recall_location(&self) -> Option<(PathBuf, Option<usize>)> {
        let recall = self.recall.as_ref()?;
        let entry = recall.entries.get(recall.view.cursor)?;
        let file = self.history.file(self.mode)?;
        let text = std::fs::read_to_string(&file).ok()?;
        let line = text.lines().position(|line| line == entry).map(|index| index + 1);
        Some((file, line))
    }

    pub fn accept_recall(&mut self) {
        let Some(mut recall) = self.recall.take() else {
            return;
        };
        if recall.view.cursor < recall.entries.len() {
            self.query = recall.entries.swap_remove(recall.view.cursor);
            self.changed();
        }
    }

    pub fn selected(&self) -> Option<&Hit> {
        self.hits.get(self.view.cursor)
    }

    pub fn path_of(&self, hit: &Hit) -> PathBuf {
        self.root.join(&hit.relative)
    }

    pub fn tick(&mut self) {
        if !self.deadline.is_some_and(|deadline| Instant::now() >= deadline) {
            return;
        }
        self.deadline = None;
        let root = self.root.clone();
        let query = self.query.clone();
        let generation = self.generation;
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(SearchEvent::Content(generation, grep(&root, &query)));
        });
    }

    pub fn handle(&mut self, event: SearchEvent) {
        match event {
            SearchEvent::Files(Ok(files)) => {
                self.files = files;
                if self.mode == Mode::Name {
                    self.filter();
                }
            }
            SearchEvent::Files(Err(error)) => {
                if self.mode == Mode::Name {
                    self.error = Some(error);
                }
            }
            SearchEvent::Content(generation, result) => {
                if generation != self.generation {
                    return;
                }
                self.busy = false;
                match result {
                    Ok(hits) => self.hits = hits,
                    Err(error) => {
                        self.hits.clear();
                        self.error = Some(error);
                    }
                }
            }
        }
    }

    fn changed(&mut self) {
        self.generation += 1;
        self.view.reset();
        self.error = None;
        match self.mode {
            Mode::Name | Mode::Changes | Mode::Recent => self.filter(),
            Mode::Content => {
                if self.query.chars().count() < MIN_CONTENT_QUERY {
                    self.hits.clear();
                    self.busy = false;
                    self.deadline = None;
                } else {
                    self.busy = true;
                    self.deadline = Some(Instant::now() + DEBOUNCE);
                }
            }
        }
    }

    fn filter(&mut self) {
        let files = match self.mode {
            Mode::Name => filter_files(&self.files, &self.query),
            Mode::Changes => filter_files(&self.changes, &self.query),
            Mode::Recent => filter_in_order(&self.recent, &self.query),
            Mode::Content => return,
        };
        self.hits = files
            .into_iter()
            .map(|relative| Hit {
                relative,
                line: None,
                text: String::new(),
            })
            .collect();
    }
}

fn rg(root: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let output = Command::new("rg")
        .args(args)
        .current_dir(root)
        .output()
        .map_err(|error| format!("rg を実行できません: {error}"))?;
    match output.status.code() {
        Some(0 | 1) => Ok(output.stdout),
        _ => Err(String::from_utf8_lossy(&output.stderr)
            .lines()
            .last()
            .unwrap_or("rg が失敗しました")
            .to_string()),
    }
}

fn list_files(root: &Path) -> Result<Vec<String>, String> {
    let output = rg(root, &["--files", "--null", "--hidden", "-g", "!.git", "."])?;
    let mut files: Vec<String> = output
        .split(|byte| *byte == 0)
        .filter(|path| !path.is_empty())
        .map(relative)
        .collect();
    files.sort();
    Ok(files)
}

fn grep(root: &Path, query: &str) -> Result<Vec<Hit>, String> {
    let output = rg(
        root,
        &[
            "--null",
            "-n",
            "--no-heading",
            "--color",
            "never",
            "--smart-case",
            "-F",
            "--max-count",
            "1",
            "--hidden",
            "-g",
            "!.git",
            "--",
            query,
            ".",
        ],
    )?;
    Ok(parse_grep(&output))
}

fn relative(path: &[u8]) -> String {
    let path = String::from_utf8_lossy(path);
    path.strip_prefix("./").unwrap_or(&path).to_string()
}

fn parse_grep(output: &[u8]) -> Vec<Hit> {
    let mut hits: Vec<Hit> = output
        .split(|byte| *byte == b'\n')
        .filter_map(|record| {
            let nul = record.iter().position(|byte| *byte == 0)?;
            let rest = String::from_utf8_lossy(&record[nul + 1..]);
            let (number, text) = rest.split_once(':')?;
            let text: String = text
                .trim()
                .chars()
                .map(|c| if c.is_control() { ' ' } else { c })
                .take(MAX_TEXT)
                .collect();
            Some(Hit {
                relative: relative(&record[..nul]),
                line: number.parse().ok(),
                text,
            })
        })
        .collect();
    hits.sort_by(|a, b| a.relative.cmp(&b.relative));
    hits.truncate(MAX_HITS);
    hits
}

fn filter_in_order(files: &[String], query: &str) -> Vec<String> {
    let terms: Vec<&str> = query.split_whitespace().collect();
    let sensitive = query.chars().any(char::is_uppercase);
    files
        .iter()
        .filter(|file| {
            let lowered;
            let haystack = if sensitive {
                file.as_str()
            } else {
                lowered = file.to_lowercase();
                lowered.as_str()
            };
            terms.iter().all(|term| haystack.contains(term))
        })
        .take(MAX_HITS)
        .cloned()
        .collect()
}

fn filter_files(files: &[String], query: &str) -> Vec<String> {
    let terms: Vec<&str> = query.split_whitespace().collect();
    if terms.is_empty() {
        return files.iter().take(MAX_HITS).cloned().collect();
    }
    let sensitive = query.chars().any(char::is_uppercase);
    let mut matched: Vec<(bool, &String)> = files
        .iter()
        .filter_map(|file| {
            let lowered;
            let haystack = if sensitive {
                file.as_str()
            } else {
                lowered = file.to_lowercase();
                lowered.as_str()
            };
            if !terms.iter().all(|term| haystack.contains(term)) {
                return None;
            }
            let name = haystack.rsplit_once('/').map_or(haystack, |(_, name)| name);
            let in_name = terms.iter().all(|term| name.contains(term));
            Some((!in_name, file))
        })
        .collect();
    matched.sort_by_key(|(outside_name, file)| (*outside_name, file.len(), file.as_str()));
    matched
        .into_iter()
        .take(MAX_HITS)
        .map(|(_, file)| file.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files() -> Vec<String> {
        ["src/app.rs", "src/ui.rs", "docs/App Guide.md", "app/readme.md", "Cargo.toml"]
            .map(String::from)
            .to_vec()
    }

    #[test]
    fn filters_by_all_terms_and_prefers_file_name_matches() {
        assert_eq!(
            filter_files(&files(), "app"),
            ["src/app.rs", "docs/App Guide.md", "app/readme.md"]
        );
        assert_eq!(filter_files(&files(), "App"), ["docs/App Guide.md"]);
        assert_eq!(filter_files(&files(), "src ui"), ["src/ui.rs"]);
        assert_eq!(filter_files(&files(), "  ").len(), 5);
        assert!(filter_files(&files(), "zzz").is_empty());
    }

    #[test]
    fn filters_recent_files_without_reordering() {
        let recent = ["src/ui.rs", "docs/App Guide.md", "src/app.rs"].map(String::from);
        assert_eq!(filter_in_order(&recent, ""), recent);
        assert_eq!(filter_in_order(&recent, "app"), ["docs/App Guide.md", "src/app.rs"]);
        assert_eq!(filter_in_order(&recent, "src rs"), ["src/ui.rs", "src/app.rs"]);
        assert_eq!(filter_in_order(&recent, "App"), ["docs/App Guide.md"]);
    }

    #[test]
    fn parses_grep_records() {
        let output = b"./src/b.rs\x0012:\tlet x = 1;\n./a b.md\x003:title: x\nBinary file ./bin matches\n";
        assert_eq!(
            parse_grep(output),
            [
                Hit {
                    relative: "a b.md".to_string(),
                    line: Some(3),
                    text: "title: x".to_string(),
                },
                Hit {
                    relative: "src/b.rs".to_string(),
                    line: Some(12),
                    text: "let x = 1;".to_string(),
                },
            ]
        );
    }
}
