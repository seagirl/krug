use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{bail, Context, Result};

use crate::preview;

pub const EDITOR: &str = "hx";
pub const DIFF: [&str; 2] = ["leaf", "diff"];

pub struct Rex {
    block: String,
    cwd: PathBuf,
    main: String,
    stacked: Vec<String>,
    counter: usize,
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
        })
    }

    pub fn open(&mut self, location: &OsStr, focus: bool) -> Result<()> {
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
        let label = format!("{}-{}-{}", self.main, std::process::id(), self.counter);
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
        let label = format!("{}-{name}", self.main);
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
        let label = format!("{}-{name}", self.main);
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

    pub fn reload_all(&self) -> bool {
        let mut reloaded = false;
        for label in self.stacked.iter().chain([&self.main]) {
            if matches!(send(label, "\x1b"), Ok(true)) {
                reloaded |= matches!(send(label, ":reload-all\r"), Ok(true));
            }
        }
        reloaded
    }

    pub fn close_all(&self) {
        for label in self.stacked.iter().chain([&self.main]) {
            if matches!(send(label, "\x1b"), Ok(true)) {
                let _ = send(label, ":quit-all\r");
            }
        }
    }

    fn split_main(&self, location: &OsStr, focus: bool) -> Result<()> {
        let command = [OsStr::new(EDITOR), location];
        for name in ["preview", "openapi", "diff"] {
            let anchor = format!("{}-{name}", self.main);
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
    fn open_command_quotes_only_when_needed() {
        let command = |path: &str, line| open_command(&location(Path::new(path), line));
        assert_eq!(command("/a/src/main.rs", None), ":open /a/src/main.rs\r");
        assert_eq!(command("/a/src/main.rs", Some(12)), ":open /a/src/main.rs:12\r");
        assert_eq!(command("/a/my file.md", Some(3)), ":open '/a/my file.md:3'\r");
        assert_eq!(command("/a/it's 100%.md", None), ":open '/a/it''s 100%.md'\r");
        assert_eq!(command("/a/日本語.md", None), ":open '/a/日本語.md'\r");
    }
}
