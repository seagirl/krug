use std::ffi::OsString;
use std::fs;
use std::io::{self, BufRead};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result};

pub const FLAG: &str = "--preview";
pub const PROGRAM: [&str; 2] = ["glow", "-p"];

pub fn queue_path(state: &Path) -> PathBuf {
    state.with_extension("next")
}

pub fn request(target: &Path, path: &Path) -> Result<()> {
    fs::write(target, path.as_os_str().as_bytes())
        .with_context(|| format!("書き込めません: {}", target.display()))
}

pub fn run(state: &Path) -> Result<()> {
    let queue = queue_path(state);
    loop {
        let path = OsString::from_vec(fs::read(state)?);
        let mut command = Command::new(PROGRAM[0]);
        command.arg(PROGRAM[1]);
        if let Ok((columns, _)) = ratatui::crossterm::terminal::size() {
            command.arg("-w").arg(columns.to_string());
        }
        if let Err(error) = command.arg(&path).status() {
            eprintln!("{} を起動できません: {error}", PROGRAM[0]);
            eprintln!("Enter で閉じます");
            let _ = io::stdin().lock().read_line(&mut String::new());
            let _ = fs::remove_file(&queue);
        }
        if fs::rename(&queue, state).is_err() {
            break;
        }
    }
    let _ = fs::remove_file(state);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::tests::fixture;

    #[test]
    fn stores_the_requested_path_verbatim() {
        let root = fixture("preview");
        let state = root.join("state");
        let queue = queue_path(&state);
        assert_eq!(queue, root.join("state.next"));
        request(&queue, Path::new("/a/メモ 1.md")).unwrap();
        fs::rename(&queue, &state).unwrap();
        assert_eq!(
            OsString::from_vec(fs::read(&state).unwrap()),
            OsString::from("/a/メモ 1.md")
        );
    }
}
