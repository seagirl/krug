use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

pub fn resolve(base: &Path, name: &str) -> Result<PathBuf, String> {
    let relative = Path::new(name);
    let valid = !name.is_empty()
        && relative
            .components()
            .all(|component| matches!(component, Component::Normal(_)));
    if !valid {
        return Err("名前に使えない指定が含まれています".to_string());
    }
    Ok(base.join(relative.components().collect::<PathBuf>()))
}

pub fn create(path: &Path, directory: bool) -> Result<(), String> {
    ensure_absent(path)?;
    let result = if directory {
        fs::create_dir_all(path)
    } else {
        create_parent(path).and_then(|()| fs::File::create_new(path).map(drop))
    };
    result.map_err(text)
}

pub fn rename(from: &Path, to: &Path) -> Result<(), String> {
    ensure_absent(to)?;
    create_parent(to)
        .and_then(|()| fs::rename(from, to))
        .map_err(text)
}

pub fn delete(path: &Path) -> Result<(), String> {
    let metadata = path.symlink_metadata().map_err(text)?;
    let result = if metadata.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    };
    result.map_err(text)
}

pub fn stage(root: &Path, path: &Path) -> Result<(), String> {
    git(root, &["add", "--"], path)
}

pub fn unstage(root: &Path, path: &Path) -> Result<(), String> {
    git(root, &["restore", "--staged", "--"], path)
}

pub fn discard(root: &Path, path: &Path) -> Result<(), String> {
    git(root, &["restore", "--source=HEAD", "--staged", "--worktree", "--"], path)
}

fn git(root: &Path, args: &[&str], path: &Path) -> Result<(), String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .arg(path)
        .output()
        .map_err(|error| format!("git を実行できません: {error}"))?;
    if output.status.success() {
        return Ok(());
    }
    Err(String::from_utf8_lossy(&output.stderr)
        .lines()
        .last()
        .unwrap_or("git が失敗しました")
        .to_string())
}

pub fn trash(path: &Path) -> Result<(), String> {
    match Command::new("trash").arg(path).output() {
        Ok(output) if output.status.success() => return Ok(()),
        Ok(output) => {
            return Err(String::from_utf8_lossy(&output.stderr)
                .lines()
                .last()
                .unwrap_or("trash が失敗しました")
                .to_string())
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(text(error)),
    }
    let home = std::env::var_os("HOME").ok_or("HOME が未設定です")?;
    move_to_trash(path, &PathBuf::from(home).join(".Trash"))
}

fn move_to_trash(path: &Path, trash_dir: &Path) -> Result<(), String> {
    if !trash_dir.is_dir() {
        return Err("ゴミ箱が見つかりません".to_string());
    }
    let name = path.file_name().ok_or("名前を取得できません")?;
    let name = name.to_string_lossy();
    let mut target = trash_dir.join(name.as_ref());
    let mut suffix = 2;
    while target.symlink_metadata().is_ok() {
        target = trash_dir.join(format!("{name} {suffix}"));
        suffix += 1;
    }
    fs::rename(path, target).map_err(text)
}

pub fn transfer(from: &Path, dir: &Path, cut: bool) -> Result<PathBuf, String> {
    let metadata = from.symlink_metadata().map_err(text)?;
    if metadata.is_dir() && dir.starts_with(from) {
        return Err("自分自身の中には貼り付けられません".to_string());
    }
    if cut && from.parent() == Some(dir) {
        return Ok(from.to_path_buf());
    }
    let name = from.file_name().ok_or("名前を取得できません")?;
    let target = free_name(dir, &name.to_string_lossy(), metadata.is_dir());
    let result = if cut {
        fs::rename(from, &target)
    } else {
        copy(from, &target)
    };
    result.map(|()| target).map_err(text)
}

fn free_name(dir: &Path, name: &str, is_dir: bool) -> PathBuf {
    let (stem, extension) = match name.rfind('.') {
        Some(dot) if dot > 0 && !is_dir => name.split_at(dot),
        _ => (name, ""),
    };
    let mut target = dir.join(name);
    let mut suffix = 1;
    while target.symlink_metadata().is_ok() {
        target = dir.join(format!("{stem}_{suffix}{extension}"));
        suffix += 1;
    }
    target
}

fn copy(from: &Path, to: &Path) -> io::Result<()> {
    let metadata = from.symlink_metadata()?;
    if metadata.is_symlink() {
        return std::os::unix::fs::symlink(fs::read_link(from)?, to);
    }
    if !metadata.is_dir() {
        return fs::copy(from, to).map(drop);
    }
    fs::create_dir(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        copy(&entry.path(), &to.join(entry.file_name()))?;
    }
    Ok(())
}

fn ensure_absent(path: &Path) -> Result<(), String> {
    if path.symlink_metadata().is_ok() {
        return Err("すでに存在します".to_string());
    }
    Ok(())
}

fn create_parent(path: &Path) -> io::Result<()> {
    path.parent().map_or(Ok(()), fs::create_dir_all)
}

fn text(error: io::Error) -> String {
    error.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::tests::fixture;

    #[test]
    fn stages_unstages_and_discards_changes() {
        use crate::git::{GitStatus, Stage};

        let root = fixture("git-ops");
        fs::remove_dir_all(root.join(".git")).unwrap();
        let run = |args: &[&str]| {
            let status = Command::new("git")
                .arg("-C")
                .arg(&root)
                .args(["-c", "user.name=krug", "-c", "user.email=krug@example.invalid"])
                .args(args)
                .output()
                .unwrap()
                .status;
            assert!(status.success(), "git {args:?}");
        };
        run(&["init", "-q"]);
        run(&["add", "b.txt"]);
        run(&["commit", "-q", "-m", "first"]);
        let path = root.join("b.txt");
        let stage_of = || GitStatus::load(&root).unwrap().stage(&path);

        fs::write(&path, "changed").unwrap();
        assert_eq!(stage_of(), Some(Stage::Unstaged));
        stage(&root, &path).unwrap();
        assert_eq!(stage_of(), Some(Stage::Staged));
        fs::write(&path, "changed again").unwrap();
        assert_eq!(stage_of(), Some(Stage::Partial));
        stage(&root, &path).unwrap();
        unstage(&root, &path).unwrap();
        assert_eq!(stage_of(), Some(Stage::Unstaged));
        stage(&root, &path).unwrap();
        discard(&root, &path).unwrap();
        assert_eq!(stage_of(), None);
        assert_eq!(fs::read_to_string(&path).unwrap(), "");
        assert!(discard(&root, &root.join("A.txt")).is_err());
    }

    #[test]
    fn resolves_only_plain_relative_names() {
        let base = Path::new("/base");
        assert_eq!(resolve(base, "a/b.txt"), Ok(PathBuf::from("/base/a/b.txt")));
        assert_eq!(resolve(base, "dir/"), Ok(PathBuf::from("/base/dir")));
        assert!(resolve(base, "").is_err());
        assert!(resolve(base, "../x").is_err());
        assert!(resolve(base, "/etc/x").is_err());
        assert!(resolve(base, "./x").is_err());
    }

    #[test]
    fn creates_renames_and_deletes() {
        let root = fixture("ops");
        create(&root.join("n/file.txt"), false).unwrap();
        create(&root.join("n/dir"), true).unwrap();
        assert!(create(&root.join("n/file.txt"), false).is_err());
        rename(&root.join("n/file.txt"), &root.join("m/renamed.txt")).unwrap();
        assert!(root.join("m/renamed.txt").is_file());
        assert!(!root.join("n/file.txt").exists());
        assert!(rename(&root.join("A.txt"), &root.join("b.txt")).is_err());
        assert!(root.join("A.txt").exists());
        delete(&root.join("m/renamed.txt")).unwrap();
        delete(&root.join("src")).unwrap();
        assert!(!root.join("src").exists());
        assert!(delete(&root.join("missing")).is_err());
    }

    #[test]
    fn copies_and_moves_without_overwriting() {
        let root = fixture("transfer");
        fs::write(root.join("src/main.rs"), "main").unwrap();
        let copied = transfer(&root.join("src"), &root.join("Docs"), false).unwrap();
        assert_eq!(copied, root.join("Docs/src"));
        assert_eq!(fs::read_to_string(copied.join("main.rs")).unwrap(), "main");
        assert!(copied.join("deep/leaf.rs").is_file());
        assert!(root.join("src/main.rs").is_file());

        let again = transfer(&root.join("src"), &root.join("Docs"), false).unwrap();
        assert_eq!(again, root.join("Docs/src_1"));
        let file = transfer(&root.join("A.txt"), &root, false).unwrap();
        assert_eq!(file, root.join("A_1.txt"));

        assert!(transfer(&root.join("src"), &root.join("src/deep"), false).is_err());
        assert!(transfer(&root.join("missing"), &root, false).is_err());
        assert_eq!(transfer(&root.join("b.txt"), &root, true), Ok(root.join("b.txt")));

        let moved = transfer(&root.join("b.txt"), &root.join("Docs"), true).unwrap();
        assert_eq!(moved, root.join("Docs/b.txt"));
        assert!(!root.join("b.txt").exists());
    }

    #[test]
    fn moves_into_the_trash_without_overwriting() {
        let root = fixture("trash");
        let trash_dir = root.join("Docs");
        assert!(move_to_trash(&root.join("A.txt"), &root.join("no-trash")).is_err());
        move_to_trash(&root.join("A.txt"), &trash_dir).unwrap();
        fs::write(root.join("A.txt"), "second").unwrap();
        move_to_trash(&root.join("A.txt"), &trash_dir).unwrap();
        assert!(!root.join("A.txt").exists());
        assert!(trash_dir.join("A.txt").is_file());
        assert_eq!(fs::read_to_string(trash_dir.join("A.txt 2")).unwrap(), "second");
    }
}
