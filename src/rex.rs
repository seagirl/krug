use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::SystemTime;

use anyhow::{bail, Context, Result};

use crate::helix::{self, State};
use crate::preview;

pub const EDITOR: &str = "hx";
pub const DIFF: [&str; 2] = ["leaf", "diff"];
const EDITOR_NAMES: [&str; 2] = [EDITOR, "helix"];
const EDITOR_LABELS: usize = 3;

pub struct Rex {
    block: String,
    cwd: PathBuf,
    main: String,
    stacked: Vec<String>,
    counter: usize,
    watched: HashMap<PathBuf, Option<SystemTime>>,
    changes: Option<HashMap<PathBuf, Option<SystemTime>>>,
    pending: bool,
    stale: HashSet<String>,
    warned: bool,
}

impl Rex {
    pub fn detect(cwd: PathBuf) -> Option<Self> {
        let block = std::env::var("REX_BLOCK").ok().filter(|block| !block.is_empty())?;
        Some(Self {
            main: format!("krug-{block}"),
            block,
            cwd,
            stacked: Vec::new(),
            counter: 0,
            watched: HashMap::new(),
            changes: None,
            pending: false,
            stale: HashSet::new(),
            warned: false,
        })
    }

    pub fn watch(&mut self, path: &Path) {
        self.watched.insert(path.to_path_buf(), modified(path));
    }

    pub fn watch_changes<'a>(&mut self, paths: impl Iterator<Item = &'a Path>) {
        let changes = paths.map(|path| (path.to_path_buf(), modified(path))).collect();
        let previous = self.changes.replace(changes);
        self.pending |= previous.is_some() && previous != self.changes;
    }

    pub fn sync(&mut self) -> bool {
        if changed(&mut self.watched) | std::mem::take(&mut self.pending) {
            self.stale = self.stacked.iter().chain([&self.main]).cloned().collect();
            self.warned = false;
        }
        let mut blocked = false;
        self.stale.retain(|label| match capture(label).as_deref().map(helix::state) {
            Some(State::Idle) => {
                reload(label);
                false
            }
            Some(State::Modified) => {
                blocked = true;
                true
            }
            Some(State::Busy) => true,
            Some(State::Unknown) | None => false,
        });
        let warn = blocked && !self.warned;
        self.warned |= blocked;
        warn
    }

    fn base(&self) -> String {
        format!("krug-{}", self.block)
    }

    fn find_editor(&mut self) {
        if probe(&self.main) == Some(true) {
            return;
        }
        let base = self.base();
        let labels = (1..=EDITOR_LABELS).map(|number| match number {
            1 => base.clone(),
            number => format!("{base}-{number}"),
        });
        let candidates: Vec<(String, Option<bool>)> = labels
            .map(|label| {
                let probed = probe(&label);
                (label, probed)
            })
            .collect();
        self.main = choose(&candidates).unwrap_or(base);
    }

    pub fn open(&mut self, location: &OsStr, focus: bool) -> Result<()> {
        self.find_editor();
        if send(&self.main, "\x1b")? && send(&self.main, &open_command(location))? {
            if focus {
                let _ = rex(["focus", &self.main].map(OsStr::new));
            }
            return Ok(());
        }
        self.split_main(location, focus)
    }

    pub fn open_below(&mut self, location: &OsStr, focus: bool) -> Result<()> {
        self.counter += 1;
        let label = format!("{}-{}-{}", self.base(), std::process::id(), self.counter);
        while let Some(anchor) = self.stacked.last() {
            if self.split(anchor, "below", &label, &[OsStr::new(EDITOR), location], focus)?.is_ok() {
                self.stacked.push(label);
                return Ok(());
            }
            self.stacked.pop();
        }
        if self.split(&self.main, "below", &label, &[OsStr::new(EDITOR), location], focus)?.is_ok() {
            self.stacked.push(label);
            return Ok(());
        }
        self.split_main(location, focus)
    }

    pub fn preview_state(&self, name: &str, path: &Path) -> Result<Option<PathBuf>> {
        let label = format!("{}-{name}", self.base());
        let state = std::env::temp_dir().join(&label);
        let queue = preview::queue_path(&state);
        preview::request(&queue, path)?;
        if send(&label, "q")? {
            return Ok(None);
        }
        let _ = std::fs::remove_file(&queue);
        preview::request(&state, path)?;
        Ok(Some(state))
    }

    pub fn run_below(&self, name: &str, command: &[&OsStr]) -> Result<()> {
        let label = format!("{}-{name}", self.base());
        for anchor in self.stacked.iter().rev().chain([&self.main]) {
            if self.split(anchor, "below", &label, command, true)?.is_ok() {
                return Ok(());
            }
        }
        if let Err(message) = self.split(&self.block, "right", &label, command, true)? {
            bail!("{message}");
        }
        Ok(())
    }

    pub fn reload_all(&mut self) -> bool {
        changed(&mut self.watched);
        self.pending = false;
        self.stale.clear();
        let mut reloaded = false;
        for label in self.stacked.iter().chain([&self.main]) {
            reloaded |= reload(label);
        }
        reloaded
    }

    pub fn close_all(&self) {
        for label in self.stacked.iter().chain([&self.main]) {
            if probe(label) != Some(false) && matches!(send(label, "\x1b"), Ok(true)) {
                let _ = send(label, ":quit-all\r");
            }
        }
    }

    fn split_main(&self, location: &OsStr, focus: bool) -> Result<()> {
        let command = [OsStr::new(EDITOR), location];
        for name in ["preview", "openapi", "diff"] {
            let anchor = format!("{}-{name}", self.base());
            if self.split(&anchor, "above", &self.main, &command, focus)?.is_ok() {
                return Ok(());
            }
        }
        if let Err(message) = self.split(&self.block, "right", &self.main, &[OsStr::new(EDITOR), location], focus)? {
            bail!("{message}");
        }
        Ok(())
    }

    fn split(
        &self,
        anchor: &str,
        direction: &str,
        label: &str,
        command: &[&OsStr],
        focus: bool,
    ) -> Result<Result<(), String>> {
        let direction = format!("--split={direction}");
        let mut args: Vec<&OsStr> = ["split", "-b", anchor, &direction, "--interactive", "--cwd"]
            .map(OsStr::new)
            .to_vec();
        args.push(self.cwd.as_os_str());
        args.extend(["--label", label].map(OsStr::new));
        if !focus {
            args.push(OsStr::new("--focus=false"));
        }
        args.push(OsStr::new("--"));
        args.extend(command);
        rex(args)
    }
}

fn reload(label: &str) -> bool {
    probe(label) != Some(false)
        && matches!(send(label, "\x1b"), Ok(true))
        && matches!(send(label, ":reload-all\r"), Ok(true))
}

fn probe(label: &str) -> Option<bool> {
    let output = Command::new("rex")
        .args(["block", "call", "-b", label, "process"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    runs_editor(&String::from_utf8_lossy(&output.stdout))
}

fn runs_editor(process: &str) -> Option<bool> {
    let process: serde_json::Value = serde_json::from_str(process).ok()?;
    let foreground = process.get("foreground")?;
    let name = foreground.get("name")?.as_str()?;
    let invoked = foreground
        .get("argv0")
        .and_then(|argv0| argv0.as_str())
        .and_then(|argv0| Path::new(argv0).file_name())
        .and_then(|name| name.to_str());
    Some(EDITOR_NAMES.contains(&name) || invoked.is_some_and(|name| EDITOR_NAMES.contains(&name)))
}

fn choose(candidates: &[(String, Option<bool>)]) -> Option<String> {
    let running = candidates.iter().find(|(_, probed)| *probed == Some(true));
    let free = candidates.iter().find(|(_, probed)| probed.is_none());
    running.or(free).map(|(label, _)| label.clone())
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|metadata| metadata.modified()).ok()
}

fn changed(watched: &mut HashMap<PathBuf, Option<SystemTime>>) -> bool {
    let mut changed = false;
    for (path, seen) in watched {
        let now = modified(path);
        changed |= now != *seen;
        *seen = now;
    }
    changed
}

fn capture(label: &str) -> Option<String> {
    let output = Command::new("rex")
        .args(["capture", "-b", label, "--trim"])
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

fn send(label: &str, text: &str) -> Result<bool> {
    Ok(rex(["send", "-b", label, text].map(OsStr::new))?.is_ok())
}

fn rex<'a>(args: impl IntoIterator<Item = &'a OsStr>) -> Result<Result<(), String>> {
    let output = Command::new("rex")
        .args(args)
        .output()
        .context("rex を実行できません")?;
    if output.status.success() {
        return Ok(Ok(()));
    }
    let message = String::from_utf8_lossy(&output.stderr);
    let message = message.lines().last().unwrap_or("rex が失敗しました");
    Ok(Err(message.to_string()))
}

pub fn location(path: &Path, line: Option<usize>) -> OsString {
    let mut location = path.as_os_str().to_owned();
    if let Some(line) = line {
        location.push(format!(":{line}"));
    }
    location
}

fn open_command(location: &OsStr) -> String {
    format!(":open {}\r", quote(&location.to_string_lossy()))
}

fn quote(text: &str) -> String {
    let plain = text
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "/._-+@,=:".contains(c));
    if plain {
        text.to_string()
    } else {
        format!("'{}'", text.replace('\'', "''"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notices_changes_to_watched_files_once() {
        let root = crate::tree::tests::fixture("watch");
        let path = root.join("b.txt");
        let mut watched = HashMap::from([(path.clone(), modified(&path))]);
        assert!(!changed(&mut watched));
        let later = SystemTime::now() + std::time::Duration::from_secs(60);
        std::fs::File::options().write(true).open(&path).unwrap().set_modified(later).unwrap();
        assert!(changed(&mut watched));
        assert!(!changed(&mut watched));
        std::fs::remove_file(&path).unwrap();
        assert!(changed(&mut watched));
        assert!(!changed(&mut watched));
    }

    #[test]
    fn notices_changes_to_the_git_changed_files_after_the_first_load() {
        let root = crate::tree::tests::fixture("watch-git");
        let (a, b) = (root.join("A.txt"), root.join("b.txt"));
        let mut rex = Rex {
            block: String::new(),
            cwd: root.clone(),
            main: String::new(),
            stacked: Vec::new(),
            counter: 0,
            watched: HashMap::new(),
            changes: None,
            pending: false,
            stale: HashSet::new(),
            warned: false,
        };
        rex.watch_changes([a.as_path()].into_iter());
        assert!(!rex.pending);
        rex.watch_changes([a.as_path()].into_iter());
        assert!(!rex.pending);
        rex.watch_changes([a.as_path(), b.as_path()].into_iter());
        assert!(std::mem::take(&mut rex.pending));
        let later = SystemTime::now() + std::time::Duration::from_secs(60);
        std::fs::File::options().write(true).open(&b).unwrap().set_modified(later).unwrap();
        rex.watch_changes([a.as_path(), b.as_path()].into_iter());
        assert!(std::mem::take(&mut rex.pending));
        rex.watch_changes([a.as_path()].into_iter());
        assert!(std::mem::take(&mut rex.pending));
        rex.watch_changes([a.as_path()].into_iter());
        assert!(!rex.pending);
    }

    #[test]
    fn recognizes_helix_from_the_foreground_process() {
        let process = |foreground: &str| format!(r#"{{"child":{{"name":"zsh"}},"foreground":{foreground}}}"#);
        assert_eq!(runs_editor(&process(r#"{"pid":1,"name":"hx","path":"/opt/homebrew/bin/hx"}"#)), Some(true));
        assert_eq!(runs_editor(&process(r#"{"pid":1,"name":"zsh","argv0":"-zsh"}"#)), Some(false));
        assert_eq!(runs_editor(&process(r#"{"pid":1,"name":"wrapper","argv0":"/usr/local/bin/hx"}"#)), Some(true));
        assert_eq!(runs_editor(&process("null")), None);
        assert_eq!(runs_editor(""), None);
    }

    #[test]
    fn prefers_a_running_helix_then_an_unused_label() {
        let candidates = |probed: [Option<bool>; 3]| {
            ["krug-1", "krug-1-2", "krug-1-3"].map(String::from).into_iter().zip(probed).collect::<Vec<_>>()
        };
        assert_eq!(choose(&candidates([None, None, None])).unwrap(), "krug-1");
        assert_eq!(choose(&candidates([Some(false), None, None])).unwrap(), "krug-1-2");
        assert_eq!(choose(&candidates([Some(false), Some(true), None])).unwrap(), "krug-1-2");
        assert_eq!(choose(&candidates([None, Some(true), None])).unwrap(), "krug-1-2");
        assert_eq!(choose(&candidates([Some(false), Some(false), Some(false)])), None);
    }

    #[test]
    fn open_command_quotes_only_when_needed() {
        let command = |path: &str, line| open_command(&location(Path::new(path), line));
        assert_eq!(command("/a/src/main.rs", None), ":open /a/src/main.rs\r");
        assert_eq!(command("/a/src/main.rs", Some(12)), ":open /a/src/main.rs:12\r");
        assert_eq!(command("/a/my file.md", Some(3)), ":open '/a/my file.md:3'\r");
        assert_eq!(command("/a/it's 100%.md", None), ":open '/a/it''s 100%.md'\r");
        assert_eq!(command("/a/日本語.md", None), ":open '/a/日本語.md'\r");
    }
}
