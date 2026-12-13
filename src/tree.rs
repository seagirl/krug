use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

const SKIPPED_NAMES: [&str; 2] = [".git", ".DS_Store"];

struct Entry {
    path: PathBuf,
    name: String,
    is_dir: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub path: PathBuf,
    pub name: String,
    pub is_dir: bool,
    pub depth: usize,
    pub expanded: bool,
    pub last: bool,
    pub ended: Vec<bool>,
}

pub struct Tree {
    root: PathBuf,
    expanded: HashSet<PathBuf>,
    children: HashMap<PathBuf, Vec<Entry>>,
    show_hidden: bool,
    rows: Vec<Row>,
}

impl Tree {
    pub fn new(root: PathBuf) -> Self {
        let mut tree = Self {
            root,
            expanded: HashSet::new(),
            children: HashMap::new(),
            show_hidden: true,
            rows: Vec::new(),
        };
        tree.refresh();
        tree
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    pub fn refresh(&mut self) {
        self.expanded.retain(|path| path.is_dir());
        self.children.clear();
        self.children
            .insert(self.root.clone(), read_entries(&self.root, self.show_hidden));
        for path in &self.expanded {
            self.children.insert(path.clone(), read_entries(path, self.show_hidden));
        }
        self.rebuild();
    }

    pub fn toggle_hidden(&mut self) -> bool {
        self.show_hidden = !self.show_hidden;
        self.refresh();
        self.show_hidden
    }

    pub fn expand(&mut self, path: &Path) {
        if self.expanded.insert(path.to_path_buf()) {
            self.children
                .insert(path.to_path_buf(), read_entries(path, self.show_hidden));
            self.rebuild();
        }
    }

    pub fn collapse(&mut self, path: &Path) {
        if self.expanded.remove(path) {
            self.rebuild();
        }
    }

    pub fn parent_index(&self, index: usize) -> Option<usize> {
        let depth = self.rows.get(index)?.depth;
        self.rows[..index].iter().rposition(|row| row.depth < depth)
    }

    pub fn reveal(&mut self, path: &Path) -> Option<usize> {
        let mut ancestors: Vec<&Path> = path
            .ancestors()
            .skip(1)
            .take_while(|ancestor| *ancestor != self.root && ancestor.starts_with(&self.root))
            .collect();
        ancestors.reverse();
        for ancestor in ancestors {
            if self.expanded.insert(ancestor.to_path_buf()) {
                self.children
                    .insert(ancestor.to_path_buf(), read_entries(ancestor, self.show_hidden));
            }
        }
        self.rebuild();
        self.rows.iter().position(|row| row.path == path)
    }

    fn rebuild(&mut self) {
        let mut rows = Vec::new();
        self.push_rows(&self.root, &mut Vec::new(), &mut rows);
        self.rows = rows;
    }

    fn push_rows(&self, dir: &Path, ended: &mut Vec<bool>, rows: &mut Vec<Row>) {
        let Some(entries) = self.children.get(dir) else {
            return;
        };
        for (index, entry) in entries.iter().enumerate() {
            let expanded = entry.is_dir && self.expanded.contains(&entry.path);
            let last = index + 1 == entries.len();
            rows.push(Row {
                path: entry.path.clone(),
                name: entry.name.clone(),
                is_dir: entry.is_dir,
                depth: ended.len(),
                expanded,
                last,
                ended: ended.clone(),
            });
            if expanded {
                ended.push(last);
                self.push_rows(&entry.path, ended, rows);
                ended.pop();
            }
        }
    }
}

fn read_entries(dir: &Path, show_hidden: bool) -> Vec<Entry> {
    let Ok(reader) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut entries: Vec<Entry> = reader
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let hidden = !show_hidden && name.starts_with('.');
            if hidden || SKIPPED_NAMES.contains(&name.as_str()) {
                return None;
            }
            let path = entry.path();
            let is_dir = fs::metadata(&path).is_ok_and(|metadata| metadata.is_dir());
            Some(Entry { path, name, is_dir })
        })
        .collect();
    entries.sort_by_cached_key(|entry| (entry.name.to_lowercase(), entry.name.clone()));
    entries
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn fixture(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("krug-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("src/deep")).unwrap();
        fs::create_dir_all(root.join(".git")).unwrap();
        fs::create_dir_all(root.join("Docs")).unwrap();
        fs::write(root.join("src/deep/leaf.rs"), "").unwrap();
        fs::write(root.join("src/main.rs"), "").unwrap();
        fs::write(root.join("b.txt"), "").unwrap();
        fs::write(root.join("A.txt"), "").unwrap();
        fs::write(root.join(".DS_Store"), "").unwrap();
        fs::canonicalize(root).unwrap()
    }

    fn names(tree: &Tree) -> Vec<String> {
        tree.rows()
            .iter()
            .map(|row| format!("{}{}", "  ".repeat(row.depth), row.name))
            .collect()
    }

    #[test]
    fn lists_by_name_and_skips_noise() {
        let root = fixture("list");
        fs::write(root.join(".env"), "").unwrap();
        let mut tree = Tree::new(root);
        assert_eq!(names(&tree), [".env", "A.txt", "b.txt", "Docs", "src"]);
        assert!(!tree.toggle_hidden());
        assert_eq!(names(&tree), ["A.txt", "b.txt", "Docs", "src"]);
        assert!(tree.toggle_hidden());
        assert_eq!(names(&tree).len(), 5);
    }

    #[test]
    fn expands_collapses_and_remembers_nested_state() {
        let root = fixture("expand");
        let mut tree = Tree::new(root.clone());
        tree.expand(&root.join("src"));
        tree.expand(&root.join("src/deep"));
        assert_eq!(
            names(&tree),
            ["A.txt", "b.txt", "Docs", "src", "  deep", "    leaf.rs", "  main.rs"]
        );
        assert_eq!(tree.parent_index(5), Some(4));
        assert_eq!(tree.parent_index(4), Some(3));
        assert_eq!(tree.parent_index(3), None);
        tree.collapse(&root.join("src"));
        assert_eq!(names(&tree), ["A.txt", "b.txt", "Docs", "src"]);
        tree.expand(&root.join("src"));
        assert_eq!(names(&tree)[4..6], ["  deep", "    leaf.rs"]);
    }

    #[test]
    fn reveal_expands_ancestors_and_tracks_guides() {
        let root = fixture("reveal");
        let mut tree = Tree::new(root.clone());
        let index = tree.reveal(&root.join("src/deep/leaf.rs"));
        assert_eq!(index, Some(5));
        let leaf = &tree.rows()[5];
        assert_eq!((leaf.depth, leaf.last, leaf.ended.as_slice()), (2, true, [true, false].as_slice()));
        let main = &tree.rows()[6];
        assert_eq!((main.last, main.ended.as_slice()), (true, [true].as_slice()));
        assert!(tree.rows()[0].ended.is_empty());
        assert!(tree.rows()[3].last);
        assert_eq!(tree.reveal(&root.join("missing.txt")), None);
        assert_eq!(tree.reveal(Path::new("/elsewhere/x")), None);
    }

    #[test]
    fn refresh_picks_up_changes_and_drops_removed_directories() {
        let root = fixture("refresh");
        let mut tree = Tree::new(root.clone());
        tree.expand(&root.join("src"));
        fs::write(root.join("src/new.rs"), "").unwrap();
        fs::remove_dir_all(root.join("Docs")).unwrap();
        tree.refresh();
        assert_eq!(names(&tree), ["A.txt", "b.txt", "src", "  deep", "  main.rs", "  new.rs"]);
        fs::remove_dir_all(root.join("src")).unwrap();
        tree.refresh();
        assert_eq!(names(&tree), ["A.txt", "b.txt"]);
    }
}
