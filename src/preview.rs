use std::ffi::OsString;
use std::fs;
use std::io::{self, BufRead, Read};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result};

pub const FLAG: &str = "--preview";
const MDROLL: &str = "mdroll";
const GLOW: &str = "glow";
const OPENAPI: &str = "openapi-tui";
const MARKDOWN_EXTENSIONS: [&str; 3] = ["md", "markdown", "mdx"];
const OPENAPI_EXTENSIONS: [&str; 3] = ["yaml", "yml", "json"];

pub fn supports(path: &Path) -> bool {
    has_extension(path, &MARKDOWN_EXTENSIONS) || is_openapi(path)
}

pub fn pane(path: &Path) -> &'static str {
    if is_openapi(path) {
        "openapi"
    } else {
        "preview"
    }
}

fn has_extension(path: &Path, extensions: &[&str]) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extensions.contains(&extension.to_lowercase().as_str()))
}

fn is_openapi(path: &Path) -> bool {
    if !has_extension(path, &OPENAPI_EXTENSIONS) {
        return false;
    }
    let mut head = Vec::new();
    let read = fs::File::open(path).and_then(|file| file.take(4096).read_to_end(&mut head));
    if read.is_err() {
        return false;
    }
    let head = String::from_utf8_lossy(&head);
    head.contains("\"openapi\"") || head.lines().any(|line| line.starts_with("openapi:"))
}

pub fn arguments(path: &Path, in_rex: bool) -> Vec<OsString> {
    if is_openapi(path) {
        return vec![OPENAPI.into(), "-i".into(), path.into()];
    }
    arguments_with(locate(MDROLL), path, in_rex)
}

fn arguments_with(mdroll: Option<PathBuf>, path: &Path, in_rex: bool) -> Vec<OsString> {
    let mut arguments: Vec<OsString> = Vec::new();
    if let Some(mdroll) = mdroll {
        arguments.push(mdroll.into());
        if in_rex {
            arguments.extend(["--graphics".into(), "kitty".into()]);
        }
    } else {
        arguments.extend([GLOW.into(), "-p".into()]);
        if let Ok((columns, _)) = ratatui::crossterm::terminal::size() {
            arguments.extend(["-w".into(), columns.to_string().into()]);
        }
    }
    arguments.push(path.into());
    arguments
}

fn locate(program: &str) -> Option<PathBuf> {
    let beside = std::env::current_exe()
        .and_then(fs::canonicalize)
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf));
    let paths = std::env::var_os("PATH").unwrap_or_default();
    beside
        .into_iter()
        .chain(std::env::split_paths(&paths))
        .map(|dir| dir.join(program))
        .find(|candidate| candidate.is_file())
}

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
        let path = PathBuf::from(OsString::from_vec(fs::read(state)?));
        let arguments = arguments(&path, true);
        let mut command = Command::new(&arguments[0]);
        command.args(&arguments[1..]).env("TERM_PROGRAM", "ghostty");
        if let Err(error) = command.status() {
            eprintln!("{} を起動できません: {error}", arguments[0].to_string_lossy());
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
    fn prefers_mdroll_and_forces_graphics_only_in_rex() {
        let path = Path::new("/a/メモ 1.md");
        let text = |mdroll: bool, in_rex| {
            arguments_with(mdroll.then(|| PathBuf::from("/bin/mdroll")), path, in_rex)
                .iter()
                .map(|argument| argument.to_string_lossy().into_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(text(true, true), ["/bin/mdroll", "--graphics", "kitty", "/a/メモ 1.md"]);
        assert_eq!(text(true, false), ["/bin/mdroll", "/a/メモ 1.md"]);
        let glow = text(false, true);
        assert_eq!(glow[..2], ["glow", "-p"]);
        assert_eq!(glow.last().unwrap(), "/a/メモ 1.md");
    }

    #[test]
    fn detects_openapi_definitions_by_content() {
        let root = fixture("openapi");
        let write = |name: &str, text: &str| {
            let path = root.join(name);
            fs::write(&path, text).unwrap();
            path
        };
        let yaml = write("api.yaml", "# API\nopenapi: 3.0.3\ninfo:\n  title: a\n");
        let json = write("api.json", "{\n  \"openapi\": \"3.1.0\"\n}\n");
        let plain = write("config.yml", "name: a\nnested:\n  openapi: no\n");
        let text = write("api.txt", "openapi: 3.0.3\n");
        let notes = write("Notes.MD", "");
        assert!(supports(&yaml) && supports(&json) && supports(&notes));
        assert!(!supports(&plain) && !supports(&text));
        assert_eq!([pane(&yaml), pane(&json), pane(&notes)], ["openapi", "openapi", "preview"]);
        assert_eq!(arguments(&yaml, true), ["openapi-tui".into(), "-i".into(), yaml.into_os_string()]);
    }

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
