use std::collections::HashMap;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Modified,
    Added,
    Untracked,
    Deleted,
    Conflict,
    Ignored,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stage {
    Unstaged,
    Staged,
    Partial,
}

#[derive(Default)]
pub struct GitStatus {
    stages: HashMap<PathBuf, Stage>,
    files: HashMap<PathBuf, Kind>,
    dirs: HashMap<PathBuf, Kind>,
    prefixes: Vec<(PathBuf, Kind)>,
}

pub fn toplevel(dir: &Path) -> Option<PathBuf> {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["rev-parse", "--show-toplevel"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let path = output.stdout.strip_suffix(b"\n").unwrap_or(&output.stdout);
    Some(PathBuf::from(OsStr::from_bytes(path)))
}

impl GitStatus {
    pub fn load(toplevel: &Path) -> Option<Self> {
        let output = Command::new("git")
            .arg("--no-optional-locks")
            .arg("-C")
            .arg(toplevel)
            .args(["status", "--porcelain=v1", "-z", "--ignored"])
            .output()
            .ok()?;
        output
            .status
            .success()
            .then(|| Self::parse(toplevel, &output.stdout))
    }

    fn parse(toplevel: &Path, output: &[u8]) -> Self {
        let mut status = Self::default();
        let mut records = output.split(|byte| *byte == 0);
        while let Some(record) = records.next() {
            if record.len() < 4 {
                continue;
            }
            let (x, y) = (record[0], record[1]);
            if matches!(x, b'R' | b'C') || matches!(y, b'R' | b'C') {
                records.next();
            }
            let kind = classify(x, y);
            let relative = &record[3..];
            let is_prefix = relative.ends_with(b"/");
            let relative = relative.strip_suffix(b"/").unwrap_or(relative);
            let path = toplevel.join(OsStr::from_bytes(relative));
            if kind != Kind::Ignored {
                status.stages.insert(path.clone(), stage(kind, x, y));
                let mark = if kind == Kind::Conflict {
                    Kind::Conflict
                } else {
                    Kind::Modified
                };
                for ancestor in path.ancestors().skip(1) {
                    if ancestor == toplevel || !ancestor.starts_with(toplevel) {
                        break;
                    }
                    let slot = status.dirs.entry(ancestor.to_path_buf()).or_insert(mark);
                    if mark == Kind::Conflict {
                        *slot = mark;
                    }
                }
            }
            if is_prefix {
                status.prefixes.push((path, kind));
            } else {
                status.files.insert(path, kind);
            }
        }
        status
    }

    pub fn changed_files(&self) -> impl Iterator<Item = &Path> {
        self.files
            .iter()
            .filter(|(_, kind)| **kind != Kind::Ignored)
            .map(|(path, _)| path.as_path())
    }

    pub fn changed(&self, root: &Path) -> Vec<String> {
        let prefixes = self.prefixes.iter().map(|(path, kind)| (path, kind));
        let mut paths: Vec<String> = self
            .files
            .iter()
            .chain(prefixes)
            .filter(|(_, kind)| **kind != Kind::Ignored)
            .filter_map(|(path, _)| path.strip_prefix(root).ok())
            .map(|path| path.to_string_lossy().into_owned())
            .filter(|path| !path.is_empty())
            .collect();
        paths.sort();
        paths.dedup();
        paths
    }

    pub fn stage(&self, path: &Path) -> Option<Stage> {
        self.stages.get(path).copied()
    }

    pub fn kind(&self, path: &Path, is_dir: bool) -> Option<Kind> {
        if let Some(kind) = self.files.get(path) {
            return Some(*kind);
        }
        if let Some((_, kind)) = self
            .prefixes
            .iter()
            .find(|(prefix, _)| path.starts_with(prefix))
        {
            return Some(*kind);
        }
        if is_dir {
            return self.dirs.get(path).copied();
        }
        None
    }
}

fn stage(kind: Kind, x: u8, y: u8) -> Stage {
    match (kind, x != b' ', y != b' ') {
        (Kind::Untracked | Kind::Conflict, _, _) | (_, false, _) => Stage::Unstaged,
        (_, true, false) => Stage::Staged,
        (_, true, true) => Stage::Partial,
    }
}

fn classify(x: u8, y: u8) -> Kind {
    match (x, y) {
        (b'?', _) => Kind::Untracked,
        (b'!', _) => Kind::Ignored,
        (b'U', _) | (_, b'U') | (b'A', b'A') | (b'D', b'D') => Kind::Conflict,
        (b'A', _) => Kind::Added,
        (b'D', _) | (_, b'D') => Kind::Deleted,
        _ => Kind::Modified,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_porcelain_output() {
        let top = Path::new("/repo");
        let output = b" M src/app.rs\0A  src/new.rs\0R  lib/to.rs\0lib/from.rs\0?? notes/\0!! target/\0UU docs/a/b.md\0 D gone.txt\0MM both.rs\0";
        let status = GitStatus::parse(top, output);

        assert_eq!(status.stage(Path::new("/repo/src/app.rs")), Some(Stage::Unstaged));
        assert_eq!(status.stage(Path::new("/repo/src/new.rs")), Some(Stage::Staged));
        assert_eq!(status.stage(Path::new("/repo/both.rs")), Some(Stage::Partial));
        assert_eq!(status.stage(Path::new("/repo/notes")), Some(Stage::Unstaged));
        assert_eq!(status.stage(Path::new("/repo/docs/a/b.md")), Some(Stage::Unstaged));
        assert_eq!(status.stage(Path::new("/repo/target")), None);
        assert_eq!(status.stage(Path::new("/repo/src/clean.rs")), None);

        assert_eq!(status.kind(Path::new("/repo/src/app.rs"), false), Some(Kind::Modified));
        assert_eq!(status.kind(Path::new("/repo/src/new.rs"), false), Some(Kind::Added));
        assert_eq!(status.kind(Path::new("/repo/lib/to.rs"), false), Some(Kind::Modified));
        assert_eq!(status.kind(Path::new("/repo/lib/from.rs"), false), None);
        assert_eq!(status.kind(Path::new("/repo/gone.txt"), false), Some(Kind::Deleted));
        assert_eq!(status.kind(Path::new("/repo/src/clean.rs"), false), None);

        assert_eq!(status.kind(Path::new("/repo/notes"), true), Some(Kind::Untracked));
        assert_eq!(status.kind(Path::new("/repo/notes/deep/x.md"), false), Some(Kind::Untracked));
        assert_eq!(status.kind(Path::new("/repo/target"), true), Some(Kind::Ignored));
        assert_eq!(status.kind(Path::new("/repo/target/debug/krug"), false), Some(Kind::Ignored));

        assert_eq!(status.kind(Path::new("/repo/src"), true), Some(Kind::Modified));
        assert_eq!(status.kind(Path::new("/repo/docs"), true), Some(Kind::Conflict));
        assert_eq!(status.kind(Path::new("/repo/docs/a"), true), Some(Kind::Conflict));
        assert_eq!(status.kind(Path::new("/repo/other"), true), None);
        assert_eq!(status.kind(Path::new("/repo"), true), None);

        assert_eq!(
            status.changed(top),
["both.rs", "docs/a/b.md", "gone.txt", "lib/to.rs", "notes", "src/app.rs", "src/new.rs"]
        );
        assert_eq!(status.changed(Path::new("/repo/src")), ["app.rs", "new.rs"]);
    }
}
