use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};

use ratatui::crossterm::event::{
    KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};

use crate::git::{GitStatus, Kind, Stage};
use crate::input::Input;
use crate::keymap::{Command, Keymap, Scope};
use crate::list::ListView;
use crate::ops;
use crate::search::{Mode, Search, SearchEvent};
use crate::tree::{Row, Tree};

const WHEEL_LINES: isize = 3;

#[derive(Debug, PartialEq)]
pub struct Target {
    pub path: PathBuf,
    pub line: Option<usize>,
    pub below: bool,
    pub focus: bool,
}

#[derive(Debug, PartialEq)]
pub enum Action {
    Ignored,
    Redraw,
    Open(Target),
    Refresh,
    Diff,
    Reload,
    Config,
    Preview(PathBuf),
    Copy(String),
    Quit,
    QuitAll,
}

pub enum Prompt {
    Create { base: PathBuf, input: Input },
    Rename { path: PathBuf, input: Input },
    Trash { paths: Vec<PathBuf> },
    Delete { paths: Vec<PathBuf> },
    Move { paths: Vec<PathBuf>, dir: PathBuf },
    Discard { path: PathBuf },
}

pub struct Drag {
    pub path: PathBuf,
    pub target: Option<PathBuf>,
}

impl Prompt {
    fn failure(&self) -> &'static str {
        match self {
            Self::Create { .. } => "作成できません",
            Self::Rename { .. } => "名前を変更できません",
            Self::Trash { .. } => "ゴミ箱へ移動できません",
            Self::Delete { .. } => "削除できません",
            Self::Move { .. } => "移動できません",
            Self::Discard { .. } => "変更を破棄できません",
        }
    }
}

pub struct App {
    pub tree: Tree,
    pub git: GitStatus,
    pub view: ListView,
    pub height: usize,
    pub body_top: u16,
    pub notice: Option<String>,
    pub search: Search,
    pub searching: bool,
    pub prompt: Option<Prompt>,
    pub pending: Option<char>,
    pub yanked: Option<(Vec<PathBuf>, bool)>,
    pub marked: BTreeSet<PathBuf>,
    pub visual: Option<(usize, BTreeSet<PathBuf>)>,
    pub help: Option<usize>,
    pub drag: Option<Drag>,
    pub keymap: Keymap,
    search_events: Receiver<SearchEvent>,
}

impl App {
    pub fn new(tree: Tree) -> Self {
        let (tx, search_events) = mpsc::channel();
        let search = Search::new(tree.root().to_path_buf(), tx);
        Self {
            tree,
            git: GitStatus::default(),
            view: ListView::default(),
            height: 0,
            body_top: 0,
            notice: None,
            search,
            searching: false,
            prompt: None,
            pending: None,
            yanked: None,
            marked: BTreeSet::new(),
            visual: None,
            help: None,
            drag: None,
            keymap: Keymap::default(),
            search_events,
        }
    }

    pub fn refresh(&mut self) {
        self.keep_selection(Tree::refresh);
        self.marked.retain(|path| path.symlink_metadata().is_ok());
    }

    fn targets(&self) -> Vec<PathBuf> {
        if self.marked.is_empty() {
            return self.selected().map(|row| row.path.clone()).into_iter().collect();
        }
        let mut targets: Vec<PathBuf> = Vec::new();
        for path in &self.marked {
            if !targets.iter().any(|kept| path.starts_with(kept)) {
                targets.push(path.clone());
            }
        }
        targets
    }

    fn clear_marks(&mut self) {
        self.visual = None;
        self.marked.clear();
    }

    fn toggle_mark(&mut self) {
        if self.visual.is_some() {
            return;
        }
        let Some(path) = self.selected().map(|row| row.path.clone()) else {
            return;
        };
        if !self.marked.remove(&path) {
            self.marked.insert(path);
        }
        self.move_by(1);
    }

    fn toggle_visual(&mut self) {
        self.visual = match self.visual {
            Some(_) => None,
            None => Some((self.view.cursor, self.marked.clone())),
        };
    }

    fn apply_visual(&mut self) {
        let Some((anchor, base)) = &self.visual else {
            return;
        };
        let rows = self.tree.rows();
        let (low, high) = (self.view.cursor.min(*anchor), self.view.cursor.max(*anchor));
        let mut marked = base.clone();
        marked.extend(rows.iter().take(high + 1).skip(low).map(|row| row.path.clone()));
        self.marked = marked;
    }

    fn escape(&mut self) {
        if self.visual.is_some() || !self.marked.is_empty() {
            self.clear_marks();
        } else {
            self.yanked = None;
        }
    }

    pub fn tick(&mut self) -> bool {
        self.search.tick();
        let mut changed = false;
        while let Ok(event) = self.search_events.try_recv() {
            self.search.handle(event);
            changed = true;
        }
        changed && self.searching
    }

    fn selected(&self) -> Option<&Row> {
        self.tree.rows().get(self.view.cursor)
    }

    fn len(&self) -> usize {
        if self.searching {
            match &self.search.recall {
                Some(recall) => recall.entries.len(),
                None => self.search.hits.len(),
            }
        } else {
            self.tree.rows().len()
        }
    }

    fn active_view(&mut self) -> &mut ListView {
        if self.searching {
            match &mut self.search.recall {
                Some(recall) => &mut recall.view,
                None => &mut self.search.view,
            }
        } else {
            &mut self.view
        }
    }

    fn keep_selection(&mut self, change: impl FnOnce(&mut Tree)) {
        let selected = self.selected().map(|row| row.path.clone());
        change(&mut self.tree);
        let rows = self.tree.rows();
        if let Some(index) = selected.and_then(|path| rows.iter().position(|row| row.path == path))
        {
            self.view.cursor = index;
        }
        self.view.clamp(rows.len(), self.height);
    }

    fn move_to(&mut self, index: usize) {
        let (len, height) = (self.len(), self.height);
        self.active_view().move_to(index, len, height);
    }

    fn move_by(&mut self, delta: isize) {
        let (len, height) = (self.len(), self.height);
        self.active_view().move_by(delta, len, height);
    }

    fn toggle(&mut self, row: &Row) {
        if row.expanded {
            self.keep_selection(|tree| tree.collapse(&row.path));
        } else {
            self.keep_selection(|tree| tree.expand(&row.path));
        }
    }

    fn reveal(&mut self, path: &Path) {
        if let Some(index) = self.tree.reveal(path) {
            self.view
                .center(index, self.tree.rows().len(), self.height);
        }
    }

    fn activate(&mut self, below: bool, focus: bool) -> Action {
        let Some(row) = self.selected().cloned() else {
            return Action::Ignored;
        };
        if row.is_dir {
            self.toggle(&row);
            return Action::Redraw;
        }
        Action::Open(Target {
            path: row.path,
            line: None,
            below,
            focus,
        })
    }

    fn open_hit(&mut self, below: bool, focus: bool) -> Action {
        let Some(hit) = self.search.selected().cloned() else {
            return Action::Ignored;
        };
        let path = self.search.path_of(&hit);
        if !path.exists() {
            self.notice = Some(" 削除されたファイルです".to_string());
            return Action::Redraw;
        }
        self.search.remember();
        self.searching = matches!(self.search.mode, Mode::Content | Mode::Changes) && !path.is_dir();
        self.reveal(&path);
        if path.is_dir() {
            return Action::Redraw;
        }
        Action::Open(Target {
            path,
            line: hit.line,
            below,
            focus,
        })
    }

    fn descend(&mut self) {
        let Some(row) = self.selected().cloned() else {
            return;
        };
        if !row.is_dir {
            return;
        }
        if !row.expanded {
            self.toggle(&row);
        } else if self
            .tree
            .rows()
            .get(self.view.cursor + 1)
            .is_some_and(|next| next.depth > row.depth)
        {
            self.move_by(1);
        }
    }

    fn ascend(&mut self) {
        let Some(row) = self.selected().cloned() else {
            return;
        };
        if row.is_dir && row.expanded {
            self.toggle(&row);
        } else if let Some(parent) = self.tree.parent_index(self.view.cursor) {
            self.move_to(parent);
        }
    }

    fn target_dir(&self) -> PathBuf {
        let root = self.tree.root();
        match self.selected() {
            Some(row) if row.is_dir => row.path.clone(),
            Some(row) => row.path.parent().unwrap_or(root).to_path_buf(),
            None => root.to_path_buf(),
        }
    }

    fn yank(&mut self, cut: bool) {
        let paths = self.targets();
        if paths.is_empty() {
            return;
        }
        self.notice = Some(format!(
            " {} 件を{}",
            paths.len(),
            if cut { "切り取り" } else { "コピー" }
        ));
        self.yanked = Some((paths, cut));
        self.clear_marks();
    }

    fn paste(&mut self) -> Action {
        let Some((paths, cut)) = self.yanked.clone() else {
            self.notice = Some(" 貼り付けるものがありません (y: コピー  x: 切り取り)".to_string());
            return Action::Redraw;
        };
        let dir = self.target_dir();
        let mut last = None;
        let mut error = None;
        for from in &paths {
            match ops::transfer(from, &dir, cut) {
                Ok(path) => last = Some(path),
                Err(message) => {
                    error = Some(message);
                    break;
                }
            }
        }
        if let Some(message) = error {
            self.notice = Some(format!(" 貼り付けできません: {message}"));
        }
        let Some(path) = last else {
            return Action::Redraw;
        };
        if cut {
            self.yanked = None;
        }
        self.refresh();
        self.reveal(&path);
        Action::Refresh
    }

    fn toggle_hidden(&mut self) {
        let mut shown = true;
        self.keep_selection(|tree| shown = tree.toggle_hidden());
        self.notice = Some(if shown {
            " 隠しファイルを表示".to_string()
        } else {
            " 隠しファイルを非表示".to_string()
        });
    }

    fn copy_path(&self, kind: char) -> Action {
        let lines: Vec<String> = self
            .targets()
            .iter()
            .filter_map(|path| match kind {
                'c' => Some(path.as_path()),
                'd' => path.parent(),
                'f' => path.file_name().map(Path::new),
                _ => path.file_stem().map(Path::new),
            })
            .map(|path| path.to_string_lossy().into_owned())
            .collect();
        if lines.is_empty() {
            return Action::Ignored;
        }
        Action::Copy(lines.join("\n"))
    }

    fn preview(&mut self) -> Action {
        let Some(row) = self.selected() else {
            return Action::Ignored;
        };
        let checked = match row.is_dir {
            true => Err("フォルダはプレビューできません"),
            false => crate::preview::check(&row.path),
        };
        if let Err(message) = checked {
            self.notice = Some(format!(" {message}"));
            return Action::Redraw;
        }
        Action::Preview(row.path.clone())
    }

    fn start_create(&mut self) {
        let base = self.target_dir();
        self.prompt = Some(Prompt::Create {
            base,
            input: Input::default(),
        });
    }

    fn start_rename(&mut self) {
        let Some(row) = self.selected() else {
            return;
        };
        let cursor = match row.name.rfind('.') {
            Some(dot) if dot > 0 && !row.is_dir => dot,
            _ => row.name.len(),
        };
        self.prompt = Some(Prompt::Rename {
            path: row.path.clone(),
            input: Input::new(&row.name, cursor),
        });
    }

    fn start_remove(&mut self, permanent: bool) {
        let paths = self.targets();
        if paths.is_empty() {
            return;
        }
        self.prompt = Some(if permanent {
            Prompt::Delete { paths }
        } else {
            Prompt::Trash { paths }
        });
    }

    fn handle_prompt_key(&mut self, code: KeyCode, control: bool) -> Action {
        match self.prompt.as_mut() {
            None => return Action::Ignored,
            Some(Prompt::Create { input, .. } | Prompt::Rename { input, .. }) => match code {
                KeyCode::Esc => self.prompt = None,
                KeyCode::Enter => return self.submit(),
                _ => {
                    if !input.handle(code, control) {
                        return Action::Ignored;
                    }
                }
            },
            Some(
                Prompt::Trash { .. }
                | Prompt::Delete { .. }
                | Prompt::Move { .. }
                | Prompt::Discard { .. },
            ) => match code {
                KeyCode::Char('y' | 'Y') => return self.submit(),
                _ => self.prompt = None,
            },
        }
        Action::Redraw
    }

    fn submit(&mut self) -> Action {
        let Some(prompt) = self.prompt.take() else {
            return Action::Ignored;
        };
        let result = match &prompt {
            Prompt::Create { base, input } => {
                let name = input.text().trim();
                if name.is_empty() {
                    return Action::Redraw;
                }
                ops::resolve(base, name).and_then(|path| {
                    ops::create(&path, name.ends_with('/')).map(|()| Some(path))
                })
            }
            Prompt::Rename { path, input } => {
                let base = path.parent().unwrap_or(self.tree.root());
                match ops::resolve(base, input.text().trim()) {
                    Ok(target) if target == *path => return Action::Redraw,
                    Ok(target) => ops::rename(path, &target).map(|()| Some(target)),
                    Err(message) => Err(message),
                }
            }
            Prompt::Trash { paths } => paths.iter().try_for_each(|path| ops::trash(path)).map(|()| None),
            Prompt::Delete { paths } => paths.iter().try_for_each(|path| ops::delete(path)).map(|()| None),
            Prompt::Move { paths, dir } => paths
                .iter()
                .try_fold(None, |_, path| ops::transfer(path, dir, true).map(Some)),
            Prompt::Discard { path } => ops::discard(self.tree.root(), path).map(|()| None),
        };
        let removal = matches!(
            prompt,
            Prompt::Trash { .. } | Prompt::Delete { .. } | Prompt::Move { .. }
        );
        match result {
            Ok(created) => {
                if removal {
                    self.clear_marks();
                }
                self.refresh();
                if let Some(path) = created {
                    self.reveal(&path);
                }
                Action::Refresh
            }
            Err(message) => {
                self.notice = Some(format!(" {}: {message}", prompt.failure()));
                if removal {
                    self.refresh();
                    return Action::Refresh;
                }
                Action::Redraw
            }
        }
    }

    pub fn set_git(&mut self, git: GitStatus) {
        self.search.set_changes(git.changed(self.tree.root()));
        self.git = git;
    }

    fn changed_path(&mut self) -> Option<PathBuf> {
        if self.search.mode != Mode::Changes {
            return None;
        }
        let path = self.search.selected().map(|hit| self.search.path_of(hit));
        if path.is_none() {
            self.notice = Some(" 変更ファイルがありません".to_string());
        }
        path
    }

    fn toggle_stage(&mut self) -> Action {
        let Some(path) = self.changed_path() else {
            return Action::Redraw;
        };
        let root = self.tree.root();
        let (result, done) = match self.git.stage(&path) {
            Some(Stage::Staged) => (ops::unstage(root, &path), " ステージを解除しました"),
            _ => (ops::stage(root, &path), " ステージしました"),
        };
        match result {
            Ok(()) => {
                self.notice = Some(done.to_string());
                Action::Refresh
            }
            Err(message) => {
                self.notice = Some(format!(" git の操作に失敗しました: {message}"));
                Action::Redraw
            }
        }
    }

    fn start_discard(&mut self) {
        let Some(path) = self.changed_path() else {
            return;
        };
        match self.git.kind(&path, path.is_dir()) {
            Some(Kind::Untracked | Kind::Added) => {
                self.notice = Some(" 新しいファイルは破棄できません（ツリーで削除してください）".to_string());
            }
            _ => self.prompt = Some(Prompt::Discard { path }),
        }
    }

    pub fn leave_focus(&mut self) {
        if self.searching {
            self.search.remember();
        }
    }

    fn search_move(&mut self, delta: isize) {
        self.search.remember();
        self.move_by(delta);
    }

    fn search_up(&mut self) {
        if self.search.recall.is_some() || self.search.view.cursor > 0 {
            self.move_by(-1);
        } else if !self.search.start_recall(self.height)
            && matches!(self.search.mode, Mode::Name | Mode::Content)
        {
            self.notice = Some(" 検索履歴はありません".to_string());
        }
    }

    fn edit_history(&mut self) -> Action {
        let Some((path, line)) = self.search.recall_location() else {
            return Action::Ignored;
        };
        self.search.recall = None;
        Action::Open(Target {
            path,
            line,
            below: false,
            focus: true,
        })
    }

    fn handle_recall_key(&mut self, code: KeyCode, control: bool) -> bool {
        let Some(recall) = &self.search.recall else {
            return false;
        };
        let last = recall.view.cursor + 1 >= recall.entries.len();
        match code {
            KeyCode::Enter => self.search.accept_recall(),
            KeyCode::Esc => self.search.recall = None,
            KeyCode::Down if last => self.search.recall = None,
            KeyCode::Char('n') if control && last => self.search.recall = None,
            KeyCode::Backspace | KeyCode::Char(_) if !control => {
                self.search.recall = None;
                return false;
            }
            KeyCode::Char('u') if control => {
                self.search.recall = None;
                return false;
            }
            _ => return false,
        }
        true
    }

    fn start_search(&mut self, mode: Mode) {
        self.search.open(mode);
        self.searching = true;
    }

    pub fn handle_key(&mut self, key: KeyEvent) -> Action {
        let action = match self.bound_command(&key) {
            Some(command) => self.run_command(command),
            None => self.dispatch_key(key),
        };
        self.apply_visual();
        action
    }

    fn bound_command(&self, key: &KeyEvent) -> Option<&'static Command> {
        if self.prompt.is_some() || self.help.is_some() {
            return None;
        }
        let typed = matches!(key.code, KeyCode::Char(_) | KeyCode::Backspace)
            && !key.modifiers.intersects(
                KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER,
            );
        if typed && (self.searching || self.pending.is_some()) {
            return None;
        }
        self.keymap
            .find(key)
            .filter(|command| !self.searching || command.scope != Scope::Tree)
    }

    fn run_command(&mut self, command: &Command) -> Action {
        self.pending = None;
        if command.scope == Scope::Search {
            self.leave_focus();
            self.searching = false;
        }
        let mut action = Action::Ignored;
        for (code, modifiers) in command.keys {
            action = self.dispatch_key(KeyEvent::new(*code, *modifiers));
        }
        action
    }

    fn handle_help_key(&mut self, code: KeyCode, page: usize) {
        let Some(offset) = self.help else {
            return;
        };
        self.help = match code {
            KeyCode::Down | KeyCode::Char('j') => Some(offset + 1),
            KeyCode::Up | KeyCode::Char('k') => Some(offset.saturating_sub(1)),
            KeyCode::PageDown => Some(offset + page),
            KeyCode::PageUp => Some(offset.saturating_sub(page)),
            _ => None,
        };
    }

    fn dispatch_key(&mut self, key: KeyEvent) -> Action {
        let control = key.modifiers.contains(KeyModifiers::CONTROL);
        if control && key.code == KeyCode::Char('c') {
            self.leave_focus();
            return Action::Quit;
        }
        let confirming = matches!(
            self.prompt,
            Some(
                Prompt::Trash { .. }
                    | Prompt::Delete { .. }
                    | Prompt::Move { .. }
                    | Prompt::Discard { .. }
            )
        );
        if matches!(key.code, KeyCode::Char(_))
            && key.modifiers.intersects(KeyModifiers::ALT | KeyModifiers::SUPER)
            && self.help.is_none()
            && !confirming
        {
            return Action::Ignored;
        }
        self.notice = None;
        if self.help.is_some() {
            self.handle_help_key(key.code, self.height.max(1));
            return Action::Redraw;
        }
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let page = self.height.max(1) as isize;
        if self.prompt.is_some() {
            return self.handle_prompt_key(key.code, control);
        }
        if self.searching {
            if control && key.code == KeyCode::Char('e') {
                return self.edit_history();
            }
            if self.handle_recall_key(key.code, control) {
                return Action::Redraw;
            }
            match key.code {
                KeyCode::Esc => {
                    self.search.remember();
                    self.searching = false;
                }
                KeyCode::Enter => return self.open_hit(shift, shift),
                KeyCode::Down => self.search_move(1),
                KeyCode::Up => self.search_up(),
                KeyCode::Char('n') if control => self.search_move(1),
                KeyCode::Char('p') if control => self.search_up(),
                KeyCode::PageDown => self.search_move(page),
                KeyCode::PageUp => self.search_move(-page),
                KeyCode::Backspace => self.search.pop(),
                KeyCode::Char('u') if control => self.search.clear(),
                KeyCode::Char('s') if control => return self.toggle_stage(),
                KeyCode::Char('d') if control => self.start_discard(),
                KeyCode::Char(c) if !control => self.search.push(c),
                _ => return Action::Ignored,
            }
            return Action::Redraw;
        }
        if control {
            return Action::Ignored;
        }
        if let Some(prefix) = self.pending.take() {
            match (prefix, key.code) {
                ('g', KeyCode::Char('g')) => {
                    self.move_to(0);
                    return Action::Redraw;
                }
                ('g', KeyCode::Char('c')) => {
                    self.start_search(Mode::Changes);
                    return Action::Redraw;
                }
                ('g', KeyCode::Char('o')) => {
                    self.start_search(Mode::Recent);
                    return Action::Redraw;
                }
                ('g', KeyCode::Char('D')) => return Action::Diff,
                ('g', KeyCode::Char('r')) => return Action::Reload,
                ('c', KeyCode::Char(kind @ ('c' | 'd' | 'f' | 'n'))) => {
                    return self.copy_path(kind)
                }
                _ => {}
            }
        }
        match key.code {
            KeyCode::Char('q') => return Action::Quit,
            KeyCode::Char('Q') => return Action::QuitAll,
            KeyCode::Char('R') => return Action::Refresh,
            KeyCode::Enter => return self.activate(shift, shift),
            KeyCode::Char('o') => return self.activate(true, true),
            KeyCode::Char('a') => self.start_create(),
            KeyCode::Char('r') => self.start_rename(),
            KeyCode::Char('d') => self.start_remove(false),
            KeyCode::Char('D') => self.start_remove(true),
            KeyCode::Char('s') | KeyCode::Char('/') => self.start_search(Mode::Name),
            KeyCode::Char('S') => self.start_search(Mode::Content),
            KeyCode::Down | KeyCode::Char('j') => self.move_by(1),
            KeyCode::Up | KeyCode::Char('k') => self.move_by(-1),
            KeyCode::PageDown => self.move_by(page),
            KeyCode::PageUp => self.move_by(-page),
            KeyCode::Home => self.move_to(0),
            KeyCode::Char(prefix @ ('g' | 'c')) => self.pending = Some(prefix),
            KeyCode::Char('y') => self.yank(false),
            KeyCode::Char('x') => self.yank(true),
            KeyCode::Char('Y' | 'X') => self.yanked = None,
            KeyCode::Esc => self.escape(),
            KeyCode::Char(' ') => self.toggle_mark(),
            KeyCode::Char('v') => self.toggle_visual(),
            KeyCode::Char('?') => self.help = Some(0),
            KeyCode::Char(',') => return Action::Config,
            KeyCode::Char('m') => return self.preview(),
            KeyCode::Char('p') => return self.paste(),
            KeyCode::Char('.') => self.toggle_hidden(),
            KeyCode::End | KeyCode::Char('G') => self.move_to(usize::MAX),
            KeyCode::Right | KeyCode::Char('l') => self.descend(),
            KeyCode::Left | KeyCode::Char('h') => self.ascend(),
            _ => return Action::Ignored,
        }
        Action::Redraw
    }

    pub fn handle_mouse(&mut self, mouse: MouseEvent) -> Action {
        match mouse.kind {
            MouseEventKind::ScrollDown => self.scroll(WHEEL_LINES),
            MouseEventKind::ScrollUp => self.scroll(-WHEEL_LINES),
            MouseEventKind::Down(MouseButton::Left) => self.press(mouse.row),
            MouseEventKind::Drag(MouseButton::Left) => self.drag_to(mouse.row),
            MouseEventKind::Up(MouseButton::Left) => self.release(),
            _ => Action::Ignored,
        }
    }

    fn scroll(&mut self, delta: isize) -> Action {
        if let Some(offset) = self.help {
            self.help = Some(offset.saturating_add_signed(delta));
            return Action::Redraw;
        }
        self.leave_focus();
        let (len, height) = (self.len(), self.height);
        self.active_view().scroll(delta, len, height);
        Action::Redraw
    }

    fn press(&mut self, screen_row: u16) -> Action {
        self.drag = None;
        if self.help.take().is_some() {
            return Action::Redraw;
        }
        if self.prompt.is_some() {
            return Action::Ignored;
        }
        let Some(line) = screen_row.checked_sub(self.body_top) else {
            return Action::Ignored;
        };
        let (len, height) = (self.len(), self.height);
        let Some(index) = self.active_view().index_at(line as usize, len, height) else {
            return Action::Ignored;
        };
        self.notice = None;
        self.active_view().cursor = index;
        let path = match self.selected() {
            Some(row) if !self.searching => row.path.clone(),
            _ => PathBuf::new(),
        };
        self.drag = Some(Drag { path, target: None });
        Action::Redraw
    }

    fn drag_to(&mut self, screen_row: u16) -> Action {
        if self.searching || self.drag.is_none() {
            return Action::Ignored;
        }
        let line = screen_row.saturating_sub(self.body_top) as usize;
        let (len, height) = (self.len(), self.height);
        if screen_row <= self.body_top {
            self.view.scroll(-1, len, height);
        } else if line + 1 >= height {
            self.view.scroll(1, len, height);
        }
        let row = self.view.index_at(line, len, height).and_then(|index| self.tree.rows().get(index));
        let root = self.tree.root();
        let dir = match row {
            Some(row) if row.is_dir => row.path.clone(),
            Some(row) => row.path.parent().unwrap_or(root).to_path_buf(),
            None => root.to_path_buf(),
        };
        let over = row.map(|row| row.path.clone());
        let Some(drag) = self.drag.as_mut() else {
            return Action::Ignored;
        };
        if drag.target.is_none() && over.as_ref() == Some(&drag.path) {
            return Action::Ignored;
        }
        drag.target = Some(dir);
        Action::Redraw
    }

    fn release(&mut self) -> Action {
        let Some(drag) = self.drag.take() else {
            return Action::Ignored;
        };
        let Some(dir) = drag.target else {
            return if self.searching && self.search.recall.is_some() {
                self.search.accept_recall();
                Action::Redraw
            } else if self.searching {
                self.open_hit(false, false)
            } else {
                self.activate(false, false)
            };
        };
        let mut paths = if self.marked.contains(&drag.path) {
            self.targets()
        } else {
            vec![drag.path]
        };
        if paths.iter().any(|path| dir.starts_with(path)) {
            self.notice = Some(" 自分自身の中には移動できません".to_string());
            return Action::Redraw;
        }
        paths.retain(|path| path.parent() != Some(dir.as_path()));
        if !paths.is_empty() {
            self.prompt = Some(Prompt::Move { paths, dir });
        }
        Action::Redraw
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::History;
    use crate::search::Hit;
    use crate::tree::tests::fixture;

    fn app(name: &str) -> App {
        let mut app = App::new(Tree::new(fixture(name)));
        app.height = 3;
        app.body_top = 1;
        app
    }

    fn press(app: &mut App, code: KeyCode) -> Action {
        app.handle_key(KeyEvent::new(code, KeyModifiers::NONE))
    }

    fn mouse(app: &mut App, kind: MouseEventKind, row: u16) -> Action {
        app.handle_mouse(MouseEvent {
            kind,
            column: 2,
            row,
            modifiers: KeyModifiers::NONE,
        })
    }

    fn click(app: &mut App, row: u16) -> Action {
        mouse(app, MouseEventKind::Down(MouseButton::Left), row);
        mouse(app, MouseEventKind::Up(MouseButton::Left), row)
    }

    fn selected_name(app: &App) -> &str {
        app.selected().unwrap().name.as_str()
    }

    fn open(path: PathBuf, line: Option<usize>, below: bool) -> Action {
        Action::Open(Target {
            path,
            line,
            below,
            focus: below,
        })
    }

    fn tap(path: PathBuf, line: Option<usize>) -> Action {
        Action::Open(Target {
            path,
            line,
            below: false,
            focus: false,
        })
    }

    #[test]
    fn keys_open_files_and_toggle_directories() {
        let mut app = app("keys");
        press(&mut app, KeyCode::End);
        assert_eq!(selected_name(&app), "src");
        assert_eq!(press(&mut app, KeyCode::Enter), Action::Redraw);
        assert_eq!(app.tree.rows().len(), 6);
        press(&mut app, KeyCode::Right);
        assert_eq!(selected_name(&app), "deep");
        press(&mut app, KeyCode::Down);
        assert_eq!(selected_name(&app), "main.rs");
        let path = app.selected().unwrap().path.clone();
        assert_eq!(press(&mut app, KeyCode::Enter), open(path.clone(), None, false));
        assert_eq!(
            app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT)),
            open(path.clone(), None, true)
        );
        assert_eq!(press(&mut app, KeyCode::Char('o')), open(path, None, true));
        press(&mut app, KeyCode::Left);
        assert_eq!(selected_name(&app), "src");
        press(&mut app, KeyCode::Left);
        assert_eq!(app.tree.rows().len(), 4);
        assert_eq!(selected_name(&app), "src");
        assert_eq!(press(&mut app, KeyCode::Char('Q')), Action::QuitAll);
        assert_eq!(press(&mut app, KeyCode::Char('q')), Action::Quit);
    }

    #[test]
    fn cursor_movement_keeps_the_cursor_in_view() {
        let mut app = app("scroll");
        press(&mut app, KeyCode::End);
        assert_eq!((app.view.cursor, app.view.offset), (3, 1));
        press(&mut app, KeyCode::Home);
        assert_eq!((app.view.cursor, app.view.offset), (0, 0));
        press(&mut app, KeyCode::PageDown);
        assert_eq!((app.view.cursor, app.view.offset), (3, 1));
    }

    #[test]
    fn wheel_scrolls_the_view_without_moving_the_cursor() {
        let mut app = app("wheel");
        press(&mut app, KeyCode::End);
        press(&mut app, KeyCode::Enter);
        assert_eq!(mouse(&mut app, MouseEventKind::ScrollDown, 2), Action::Redraw);
        assert_eq!((app.view.cursor, app.view.offset), (3, 3));
        mouse(&mut app, MouseEventKind::ScrollUp, 2);
        assert_eq!((app.view.cursor, app.view.offset), (3, 0));
        assert_eq!(mouse(&mut app, MouseEventKind::Moved, 2), Action::Ignored);
    }

    #[test]
    fn clicks_toggle_directories_and_open_files() {
        let mut app = app("click");
        let left = MouseEventKind::Down(MouseButton::Left);
        assert_eq!(mouse(&mut app, left, 0), Action::Ignored);
        assert_eq!(click(&mut app, 0), Action::Ignored);
        mouse(&mut app, MouseEventKind::ScrollDown, 2);
        assert_eq!(click(&mut app, 3), Action::Redraw);
        assert_eq!(selected_name(&app), "src");
        assert_eq!(app.tree.rows().len(), 6);
        assert_eq!(click(&mut app, 9), Action::Ignored);
        mouse(&mut app, MouseEventKind::ScrollDown, 2);
        let path = app.tree.root().join("src/main.rs");
        assert_eq!(click(&mut app, 3), tap(path, None));
        assert_eq!(selected_name(&app), "main.rs");

        press(&mut app, KeyCode::Char('S'));
        app.search.hits = vec![Hit {
            relative: "b.txt".to_string(),
            line: Some(4),
            text: String::new(),
        }];
        let path = app.tree.root().join("b.txt");
        assert_eq!(click(&mut app, 1), tap(path, Some(4)));
        assert!(app.searching);
    }

    #[test]
    fn creates_files_and_directories_next_to_the_selection() {
        let mut app = app("create");
        let root = app.tree.root().to_path_buf();
        let type_name = |app: &mut App, name: &str| {
            assert_eq!(press(app, KeyCode::Char('a')), Action::Redraw);
            for c in name.chars() {
                press(app, KeyCode::Char(c));
            }
            press(app, KeyCode::Enter)
        };

        assert_eq!(type_name(&mut app, "new/deep/x.rs"), Action::Refresh);
        assert!(root.join("new/deep/x.rs").is_file());
        assert_eq!(selected_name(&app), "x.rs");
        assert!(app.prompt.is_none());

        assert_eq!(type_name(&mut app, "sibling.rs"), Action::Refresh);
        assert!(root.join("new/deep/sibling.rs").is_file());

        press(&mut app, KeyCode::Left);
        assert_eq!(selected_name(&app), "deep");
        assert_eq!(type_name(&mut app, "dir/"), Action::Refresh);
        assert!(root.join("new/deep/dir").is_dir());
        assert_eq!(selected_name(&app), "dir");

        assert_eq!(type_name(&mut app, "../escape"), Action::Redraw);
        assert!(app.notice.is_some());
        assert!(!root.join("new/deep/escape").exists());
        press(&mut app, KeyCode::Up);
        assert_eq!(type_name(&mut app, "dir"), Action::Redraw);
        assert!(app.notice.as_ref().unwrap().contains("すでに存在"));

        press(&mut app, KeyCode::Char('a'));
        press(&mut app, KeyCode::Char('q'));
        assert_eq!(press(&mut app, KeyCode::Esc), Action::Redraw);
        assert!(app.prompt.is_none());
    }

    #[test]
    fn renames_and_removes_the_selected_entry() {
        let mut app = app("rename");
        let root = app.tree.root().to_path_buf();
        assert_eq!(press(&mut app, KeyCode::Char('r')), Action::Redraw);
        press(&mut app, KeyCode::Char('2'));
        assert_eq!(press(&mut app, KeyCode::Enter), Action::Refresh);
        assert!(root.join("A2.txt").is_file());
        assert!(!root.join("A.txt").exists());
        assert_eq!(selected_name(&app), "A2.txt");

        press(&mut app, KeyCode::Char('r'));
        assert_eq!(press(&mut app, KeyCode::Enter), Action::Redraw);
        press(&mut app, KeyCode::Char('r'));
        assert_eq!(press(&mut app, KeyCode::Esc), Action::Redraw);
        assert!(root.join("A2.txt").is_file());

        press(&mut app, KeyCode::Char('D'));
        assert_eq!(press(&mut app, KeyCode::Enter), Action::Redraw);
        assert!(app.prompt.is_none());
        assert!(root.join("A2.txt").is_file());
        press(&mut app, KeyCode::Char('D'));
        assert_eq!(press(&mut app, KeyCode::Char('y')), Action::Refresh);
        assert!(!root.join("A2.txt").exists());
        assert_eq!(selected_name(&app), "b.txt");

        press(&mut app, KeyCode::End);
        press(&mut app, KeyCode::Char('D'));
        press(&mut app, KeyCode::Char('y'));
        assert!(!root.join("src").exists());
        assert_eq!(press(&mut app, KeyCode::Char('R')), Action::Refresh);
    }

    #[test]
    fn lists_recent_files_and_asks_before_discarding_changes() {
        let mut app = app("recent-app");
        let root = app.tree.root().to_path_buf();
        let control = |app: &mut App, c: char| {
            app.handle_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL))
        };
        app.search.history = History::new(Some(root.join("state")));
        app.search.visit(&root.join("b.txt"));
        app.search.visit(&root.join("src/main.rs"));
        app.search.visit(Path::new("/elsewhere/x.txt"));

        press(&mut app, KeyCode::Char('g'));
        press(&mut app, KeyCode::Char('o'));
        assert!(app.searching);
        assert_eq!(app.search.mode, Mode::Recent);
        let hits: Vec<&str> = app.search.hits.iter().map(|hit| hit.relative.as_str()).collect();
        assert_eq!(hits, ["src/main.rs", "b.txt"]);
        assert_eq!(app.search.view.cursor, 1);
        assert_eq!(control(&mut app, 'd'), Action::Redraw);
        assert!(app.prompt.is_none());
        assert_eq!(press(&mut app, KeyCode::Enter), open(root.join("b.txt"), None, false));
        assert!(!app.searching);

        app.search.set_changes(vec!["b.txt".to_string()]);
        press(&mut app, KeyCode::Char('g'));
        press(&mut app, KeyCode::Char('c'));
        control(&mut app, 'd');
        assert!(matches!(&app.prompt, Some(Prompt::Discard { path }) if *path == root.join("b.txt")));
        press(&mut app, KeyCode::Char('n'));
        assert!(app.prompt.is_none());
        assert!(app.searching);
    }

    #[test]
    fn g_prefix_jumps_to_the_top_or_lists_changes() {
        let mut app = app("changes");
        let root = app.tree.root().to_path_buf();
        press(&mut app, KeyCode::End);
        press(&mut app, KeyCode::Char('g'));
        assert_eq!(app.pending, Some('g'));
        press(&mut app, KeyCode::Char('g'));
        assert_eq!((app.view.cursor, app.pending), (0, None));
        press(&mut app, KeyCode::Char('g'));
        press(&mut app, KeyCode::Down);
        assert_eq!((app.view.cursor, app.pending), (1, None));
        press(&mut app, KeyCode::Char('g'));
        assert_eq!(press(&mut app, KeyCode::Char('D')), Action::Diff);
        press(&mut app, KeyCode::Char('g'));
        assert_eq!(press(&mut app, KeyCode::Char('r')), Action::Reload);
        assert!(app.prompt.is_none());

        app.search.set_changes(
            ["src/main.rs", "gone.txt", "src/deep"].map(String::from).to_vec(),
        );
        press(&mut app, KeyCode::Char('g'));
        press(&mut app, KeyCode::Char('c'));
        assert!(app.searching);
        assert_eq!(app.search.mode, Mode::Changes);
        assert_eq!(app.search.hits.len(), 3);
        press(&mut app, KeyCode::Down);
        assert_eq!(press(&mut app, KeyCode::Enter), Action::Redraw);
        assert!(app.searching);
        assert!(app.notice.is_some());
        press(&mut app, KeyCode::Down);
        assert_eq!(press(&mut app, KeyCode::Enter), Action::Redraw);
        assert!(!app.searching);
        assert_eq!(selected_name(&app), "deep");

        press(&mut app, KeyCode::Char('g'));
        press(&mut app, KeyCode::Char('c'));
        for c in "main".chars() {
            press(&mut app, KeyCode::Char(c));
        }
        assert_eq!(app.search.hits.len(), 1);
        assert_eq!(
            press(&mut app, KeyCode::Enter),
            open(root.join("src/main.rs"), None, false)
        );
        assert!(app.searching);
        app.search.clear();
        app.search.view.cursor = 2;
        let selected = app.search.selected().unwrap().relative.clone();
        app.search.set_changes(vec!["added.txt".to_string(), selected.clone(), "z.txt".to_string()]);
        assert_eq!(app.search.selected().unwrap().relative, selected);
        press(&mut app, KeyCode::Esc);
        assert!(!app.searching);
        assert_eq!(selected_name(&app), "main.rs");
    }

    #[test]
    fn yanks_pastes_toggles_hidden_and_copies_paths() {
        let mut app = app("yank");
        let root = app.tree.root().to_path_buf();
        assert_eq!(press(&mut app, KeyCode::Char('p')), Action::Redraw);
        assert!(app.notice.is_some());

        press(&mut app, KeyCode::Char('y'));
        assert_eq!(app.yanked, Some((vec![root.join("A.txt")], false)));
        assert_eq!(press(&mut app, KeyCode::Char('p')), Action::Refresh);
        assert_eq!(selected_name(&app), "A_1.txt");
        assert!(app.yanked.is_some());

        press(&mut app, KeyCode::Char('x'));
        press(&mut app, KeyCode::End);
        assert_eq!(selected_name(&app), "src");
        assert_eq!(press(&mut app, KeyCode::Char('p')), Action::Refresh);
        assert!(root.join("src/A_1.txt").is_file());
        assert!(!root.join("A_1.txt").exists());
        assert_eq!(selected_name(&app), "A_1.txt");
        assert!(app.yanked.is_none());

        press(&mut app, KeyCode::Char('y'));
        press(&mut app, KeyCode::Esc);
        assert!(app.yanked.is_none());

        press(&mut app, KeyCode::Char('c'));
        let path = root.join("src/A_1.txt").to_string_lossy().into_owned();
        assert_eq!(press(&mut app, KeyCode::Char('c')), Action::Copy(path));
        press(&mut app, KeyCode::Char('c'));
        assert_eq!(press(&mut app, KeyCode::Char('f')), Action::Copy("A_1.txt".to_string()));
        press(&mut app, KeyCode::Char('c'));
        assert_eq!(press(&mut app, KeyCode::Char('n')), Action::Copy("A_1".to_string()));
        press(&mut app, KeyCode::Char('c'));
        let dir = root.join("src").to_string_lossy().into_owned();
        assert_eq!(press(&mut app, KeyCode::Char('d')), Action::Copy(dir));
        assert!(app.prompt.is_none());

        std::fs::write(root.join(".env"), "").unwrap();
        press(&mut app, KeyCode::Char('R'));
        app.refresh();
        let count = app.tree.rows().len();
        press(&mut app, KeyCode::Char('.'));
        assert_eq!(app.tree.rows().len(), count - 1);
        assert_eq!(selected_name(&app), "A_1.txt");
        press(&mut app, KeyCode::Char('.'));
        assert_eq!(app.tree.rows().len(), count);
    }

    #[test]
    fn marks_several_entries_and_operates_on_all_of_them() {
        let mut app = app("marks");
        let root = app.tree.root().to_path_buf();
        press(&mut app, KeyCode::Char(' '));
        press(&mut app, KeyCode::Char(' '));
        assert_eq!(app.marked.len(), 2);
        assert_eq!(selected_name(&app), "Docs");
        press(&mut app, KeyCode::Char('c'));
        assert_eq!(
            press(&mut app, KeyCode::Char('f')),
            Action::Copy("A.txt\nb.txt".to_string())
        );
        press(&mut app, KeyCode::Char('y'));
        assert!(app.marked.is_empty());
        assert_eq!(press(&mut app, KeyCode::Char('p')), Action::Refresh);
        assert!(root.join("Docs/A.txt").is_file());
        assert!(root.join("Docs/b.txt").is_file());

        press(&mut app, KeyCode::Home);
        press(&mut app, KeyCode::Char('v'));
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Down);
        assert_eq!(app.marked.len(), 3);
        press(&mut app, KeyCode::Up);
        assert_eq!(app.marked.len(), 2);
        press(&mut app, KeyCode::Char('v'));
        press(&mut app, KeyCode::End);
        assert_eq!(app.marked.len(), 2);
        press(&mut app, KeyCode::Char('D'));
        assert_eq!(press(&mut app, KeyCode::Char('y')), Action::Refresh);
        assert!(!root.join("A.txt").exists());
        assert!(!root.join("b.txt").exists());
        assert!(root.join("src").exists());
        assert!(app.marked.is_empty());

        press(&mut app, KeyCode::Char(' '));
        press(&mut app, KeyCode::Esc);
        assert!(app.marked.is_empty());

        assert_eq!(press(&mut app, KeyCode::Char('m')), Action::Redraw);
        assert!(app.notice.is_some());
        std::fs::write(root.join("src/Notes.MD"), "").unwrap();
        app.refresh();
        let path = root.join("src/Notes.MD");
        app.reveal(&path);
        assert_eq!(press(&mut app, KeyCode::Char('m')), Action::Preview(path));

        press(&mut app, KeyCode::Char('?'));
        press(&mut app, KeyCode::Down);
        assert_eq!(app.help, Some(1));
        assert_eq!(press(&mut app, KeyCode::Char('q')), Action::Redraw);
        assert!(app.help.is_none());
    }

    #[test]
    fn dragging_onto_a_directory_moves_after_confirmation() {
        let mut app = app("drag");
        app.height = 10;
        let root = app.tree.root().to_path_buf();
        let down = MouseEventKind::Down(MouseButton::Left);
        let drag = MouseEventKind::Drag(MouseButton::Left);
        let up = MouseEventKind::Up(MouseButton::Left);

        mouse(&mut app, down, 1);
        assert_eq!(mouse(&mut app, drag, 1), Action::Ignored);
        assert_eq!(mouse(&mut app, drag, 2), Action::Redraw);
        assert_eq!(app.drag.as_ref().unwrap().target, Some(root.clone()));
        assert_eq!(mouse(&mut app, up, 2), Action::Redraw);
        assert!(app.prompt.is_none());

        mouse(&mut app, down, 1);
        mouse(&mut app, drag, 4);
        assert_eq!(app.drag.as_ref().unwrap().target, Some(root.join("src")));
        assert_eq!(mouse(&mut app, up, 4), Action::Redraw);
        assert!(matches!(app.prompt, Some(Prompt::Move { .. })));
        assert_eq!(press(&mut app, KeyCode::Char('n')), Action::Redraw);
        assert!(root.join("A.txt").is_file());

        press(&mut app, KeyCode::Home);
        press(&mut app, KeyCode::Char(' '));
        press(&mut app, KeyCode::Char(' '));
        mouse(&mut app, down, 1);
        mouse(&mut app, drag, 3);
        mouse(&mut app, up, 3);
        assert_eq!(press(&mut app, KeyCode::Char('y')), Action::Refresh);
        assert!(root.join("Docs/A.txt").is_file());
        assert!(root.join("Docs/b.txt").is_file());
        assert!(!root.join("b.txt").exists());
        assert!(app.marked.is_empty());
        assert_eq!(selected_name(&app), "b.txt");

        mouse(&mut app, down, 1);
        assert_eq!(selected_name(&app), "Docs");
        mouse(&mut app, drag, 2);
        mouse(&mut app, up, 2);
        assert!(app.prompt.is_none());
        assert!(app.notice.is_some());

        mouse(&mut app, down, 2);
        assert_eq!(selected_name(&app), "A.txt");
        mouse(&mut app, drag, 9);
        mouse(&mut app, up, 9);
        assert_eq!(press(&mut app, KeyCode::Char('y')), Action::Refresh);
        assert!(root.join("A.txt").is_file());
    }

    #[test]
    fn refresh_keeps_the_selected_path() {
        let mut app = app("keep");
        press(&mut app, KeyCode::Down);
        assert_eq!(selected_name(&app), "b.txt");
        std::fs::write(app.tree.root().join("a2.txt"), "").unwrap();
        app.refresh();
        assert_eq!(selected_name(&app), "b.txt");
        assert_eq!(app.view.cursor, 2);
        std::fs::remove_file(app.tree.root().join("b.txt")).unwrap();
        app.refresh();
        assert_eq!((app.view.cursor, selected_name(&app)), (2, "Docs"));
    }

    #[test]
    fn search_keys_edit_the_query_and_open_the_hit_in_the_tree() {
        let mut app = app("search");
        assert_eq!(press(&mut app, KeyCode::Char('S')), Action::Redraw);
        assert!(app.searching);
        assert_eq!(app.search.mode, Mode::Content);
        for c in "qr".chars() {
            press(&mut app, KeyCode::Char(c));
        }
        press(&mut app, KeyCode::Char('x'));
        press(&mut app, KeyCode::Backspace);
        assert_eq!(app.search.query, "qr");
        assert!(app.search.busy);
        assert!(app.search.hits.is_empty());
        assert_eq!(press(&mut app, KeyCode::Enter), Action::Ignored);

        app.search.hits = vec![
            Hit {
                relative: "b.txt".to_string(),
                line: Some(2),
                text: "x".to_string(),
            },
            Hit {
                relative: "src/deep/leaf.rs".to_string(),
                line: Some(7),
                text: "y".to_string(),
            },
        ];
        press(&mut app, KeyCode::Down);
        let path = app.tree.root().join("src/deep/leaf.rs");
        assert_eq!(press(&mut app, KeyCode::Enter), open(path, Some(7), false));
        assert!(app.searching);
        press(&mut app, KeyCode::Esc);
        assert!(!app.searching);
        assert_eq!(selected_name(&app), "leaf.rs");

        press(&mut app, KeyCode::Char('S'));
        assert_eq!(app.search.query, "qr");
        assert_eq!(app.search.hits.len(), 2);
        assert_eq!(press(&mut app, KeyCode::Esc), Action::Redraw);
        assert!(!app.searching);
        press(&mut app, KeyCode::Char('s'));
        assert_eq!(app.search.mode, Mode::Name);
        assert!(app.search.query.is_empty());
        press(&mut app, KeyCode::Char('q'));
        assert!(app.searching);
        assert_eq!(app.search.query, "q");
    }

    #[test]
    fn recalls_search_history_above_the_first_hit() {
        let mut app = app("recall");
        let state = app.tree.root().join("state");
        app.search.history = History::new(Some(state));
        press(&mut app, KeyCode::Char('S'));
        press(&mut app, KeyCode::Up);
        assert!(app.search.recall.is_none());
        assert!(app.notice.is_some());

        for query in ["one", "two", "three"] {
            press(&mut app, KeyCode::Char('S'));
            app.search.clear();
            for c in query.chars() {
                press(&mut app, KeyCode::Char(c));
            }
            app.search.hits = vec![Hit {
                relative: "b.txt".to_string(),
                line: Some(1),
                text: String::new(),
            }];
            app.search.busy = false;
            press(&mut app, KeyCode::Esc);
            assert!(!app.searching);
        }

        press(&mut app, KeyCode::Char('S'));
        press(&mut app, KeyCode::Up);
        assert_eq!(app.search.recall.as_ref().unwrap().entries, ["one", "two"]);
        let edit = KeyEvent::new(KeyCode::Char('e'), KeyModifiers::CONTROL);
        let edited = Action::Open(Target {
            path: app.tree.root().join("state/content-history"),
            line: Some(2),
            below: false,
            focus: true,
        });
        assert_eq!(app.handle_key(edit), edited);
        assert!(app.searching);
        assert_eq!(app.handle_key(edit), Action::Ignored);
        press(&mut app, KeyCode::Up);
        press(&mut app, KeyCode::Down);
        assert!(app.search.recall.is_none());
        press(&mut app, KeyCode::Up);
        press(&mut app, KeyCode::Up);
        press(&mut app, KeyCode::Enter);
        assert!(app.searching);
        assert_eq!(app.search.query, "one");
        assert!(app.search.busy);

        press(&mut app, KeyCode::Up);
        press(&mut app, KeyCode::Esc);
        assert!(app.searching);
        press(&mut app, KeyCode::Up);
        press(&mut app, KeyCode::Char('x'));
        assert!(app.search.recall.is_none());
        assert_eq!(app.search.query, "onex");
        press(&mut app, KeyCode::Up);
        click(&mut app, 1);
        assert_eq!(app.search.query, "one");
    }

    #[test]
    fn remembers_the_query_when_attention_leaves_the_input() {
        let mut app = app("remember");
        app.search.history = History::new(Some(app.tree.root().join("state")));
        press(&mut app, KeyCode::Char('S'));
        let leave: [fn(&mut App); 4] = [
            |app| {
                press(app, KeyCode::Down);
            },
            |app| app.leave_focus(),
            |app| {
                mouse(app, MouseEventKind::ScrollDown, 1);
            },
            |app| {
                app.handle_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
            },
        ];
        for (index, leave) in leave.into_iter().enumerate() {
            app.search.clear();
            press(&mut app, KeyCode::Char('q'));
            press(&mut app, KeyCode::Char(char::from(b'0' + index as u8)));
            assert_eq!(app.search.history.load(Mode::Content).len(), index);
            app.search.hits = vec![Hit {
                relative: "b.txt".to_string(),
                line: Some(1),
                text: String::new(),
            }];
            app.search.busy = false;
            leave(&mut app);
            assert_eq!(app.search.history.load(Mode::Content).len(), index + 1);
        }
        assert_eq!(app.search.history.load(Mode::Content), ["q0", "q1", "q2", "q3"]);
    }

    #[test]
    fn configured_keys_run_commands_in_the_tree_and_the_search() {
        let mut app = app("keymap");
        app.keymap = Keymap::parse(
            "[keys]\nCmd-f = \"search\"\nCmd-S-f = \"search_content\"\nCmd-g = \"changes\"\nCmd-j = \"down\"\nCmd-d = \"trash\"\nn = \"down\"\n",
        )
        .unwrap();
        let command = |app: &mut App, c: char, shift: KeyModifiers| {
            app.handle_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::SUPER | shift))
        };
        let none = KeyModifiers::NONE;
        command(&mut app, 'j', none);
        press(&mut app, KeyCode::Char('n'));
        assert_eq!(app.view.cursor, 2);
        assert_eq!(command(&mut app, 'q', none), Action::Ignored);
        assert_eq!(press(&mut app, KeyCode::Char(',')), Action::Config);

        command(&mut app, 'f', none);
        assert!(app.searching);
        assert_eq!(app.search.mode, Mode::Name);
        press(&mut app, KeyCode::Char('n'));
        assert_eq!(command(&mut app, 'x', none), Action::Ignored);
        assert_eq!(command(&mut app, 'd', none), Action::Ignored);
        assert!(app.prompt.is_none());
        assert_eq!(app.search.query, "n");
        command(&mut app, 'f', KeyModifiers::SHIFT);
        assert!(app.searching);
        assert_eq!(app.search.mode, Mode::Content);
        command(&mut app, 'g', none);
        assert_eq!(app.search.mode, Mode::Changes);
        assert!(app.pending.is_none());
        press(&mut app, KeyCode::Esc);

        command(&mut app, 'd', none);
        assert!(matches!(app.prompt, Some(Prompt::Trash { .. })));
        press(&mut app, KeyCode::Char('n'));
        assert!(app.prompt.is_none());
        press(&mut app, KeyCode::Char('a'));
        assert_eq!(command(&mut app, 'j', none), Action::Ignored);
        assert!(matches!(&app.prompt, Some(Prompt::Create { input, .. }) if input.text().is_empty()));
    }
}
