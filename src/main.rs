mod app;
mod clipboard;
mod git;
mod helix;
mod history;
mod icons;
mod input;
mod keymap;
mod list;
mod ops;
mod preview;
mod rex;
mod search;
mod tree;
mod ui;

use std::ffi::{OsStr, OsString};
use std::io::stdout;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{self, Sender};
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use ratatui::crossterm::event::{
    self, DisableFocusChange, DisableMouseCapture, EnableFocusChange, EnableMouseCapture, Event,
    KeyEventKind, KeyboardEnhancementFlags, PopKeyboardEnhancementFlags,
    PushKeyboardEnhancementFlags,
};
use ratatui::crossterm::execute;
use ratatui::crossterm::terminal::supports_keyboard_enhancement;
use ratatui::DefaultTerminal;

use crate::app::{Action, App, Target};
use crate::git::GitStatus;
use crate::history::History;
use crate::keymap::Keymap;
use crate::rex::Rex;
use crate::tree::Tree;

const POLL_INTERVAL: Duration = Duration::from_millis(100);
const REFRESH_INTERVAL: Duration = Duration::from_secs(5);
const UNSAVED: &str = " Helix に未保存の編集があるため読み直していません（g r で読み直し）";

struct Screen {
    terminal: DefaultTerminal,
    enhanced: bool,
}

impl Screen {
    fn enter() -> Result<Self> {
        let terminal = ratatui::init();
        let enhanced = supports_keyboard_enhancement().unwrap_or(false);
        execute!(stdout(), EnableMouseCapture, EnableFocusChange)?;
        if enhanced {
            execute!(
                stdout(),
                PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
            )?;
        }
        Ok(Self { terminal, enhanced })
    }

    fn leave(&self) {
        if self.enhanced {
            let _ = execute!(stdout(), PopKeyboardEnhancementFlags);
        }
        let _ = execute!(stdout(), DisableFocusChange, DisableMouseCapture);
        ratatui::restore();
    }
}

struct GitWorker {
    toplevel: Option<PathBuf>,
    tx: Sender<Option<GitStatus>>,
    pending: bool,
}

impl GitWorker {
    fn request(&mut self) {
        let Some(toplevel) = self.toplevel.clone() else {
            return;
        };
        if self.pending {
            return;
        }
        self.pending = true;
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(GitStatus::load(&toplevel));
        });
    }
}

fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let first = args.next();
    if first.as_deref() == Some(OsStr::new(preview::FLAG)) {
        let state = args.next().context("プレビューの状態ファイルが指定されていません")?;
        return preview::run(Path::new(&state));
    }
    let root = match first {
        Some(arg) => PathBuf::from(arg),
        None => std::env::current_dir().context("現在のディレクトリを取得できません")?,
    };
    let root = std::fs::canonicalize(&root)
        .with_context(|| format!("ディレクトリを開けません: {}", root.display()))?;
    if !root.is_dir() {
        bail!("ディレクトリではありません: {}", root.display());
    }
    let toplevel = git::toplevel(&root);
    let cwd = toplevel.clone().unwrap_or_else(|| root.clone());
    let mut rex = Rex::detect(cwd.clone());
    let mut app = App::new(Tree::new(root));
    app.search.history = History::new(History::default_dir());
    match Keymap::load() {
        Ok(keymap) => app.keymap = keymap,
        Err(error) => app.notice = Some(format!(" config.toml を読み込めません: {error}")),
    }

    let previous_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = execute!(
            stdout(),
            PopKeyboardEnhancementFlags,
            DisableFocusChange,
            DisableMouseCapture
        );
        previous_hook(info);
    }));

    let mut screen = Screen::enter()?;
    let result = run(&mut screen, &mut app, &mut rex, &cwd, toplevel);
    screen.leave();
    result
}

fn run(
    screen: &mut Screen,
    app: &mut App,
    rex: &mut Option<Rex>,
    cwd: &Path,
    toplevel: Option<PathBuf>,
) -> Result<()> {
    let (tx, rx) = mpsc::channel();
    let mut git = GitWorker {
        toplevel,
        tx,
        pending: false,
    };
    git.request();
    let mut dirty = true;
    let mut refreshed_at = Instant::now();

    loop {
        if dirty {
            screen.terminal.draw(|frame| ui::draw(frame, app))?;
            dirty = false;
        }

        let action = if event::poll(POLL_INTERVAL)? {
            match event::read()? {
                Event::Key(key) if key.kind == KeyEventKind::Press => app.handle_key(key),
                Event::Mouse(mouse) => app.handle_mouse(mouse),
                Event::FocusGained => Action::Refresh,
                Event::FocusLost => {
                    app.leave_focus();
                    Action::Ignored
                }
                Event::Resize(_, _) => Action::Redraw,
                _ => Action::Ignored,
            }
        } else if refreshed_at.elapsed() >= REFRESH_INTERVAL {
            Action::Refresh
        } else {
            Action::Ignored
        };

        let action = match action {
            Action::Config => match keymap::prepare_config() {
                Ok(path) => Action::Open(Target {
                    path,
                    line: None,
                    below: false,
                    focus: true,
                }),
                Err(error) => {
                    app.notice = Some(format!(" 設定ファイルを開けません: {error}"));
                    Action::Redraw
                }
            },
            Action::Open(target) if preview::is_image(&target.path) => {
                match preview::check(&target.path) {
                    Ok(()) => {
                        app.search.visit(&target.path);
                        Action::Preview(target.path)
                    }
                    Err(message) => {
                        app.notice = Some(format!(" {message}"));
                        Action::Redraw
                    }
                }
            }
            action => action,
        };

        let mut refresh = false;
        match action {
            Action::Ignored | Action::Config => {}
            Action::Redraw => dirty = true,
            Action::Quit => return Ok(()),
            Action::QuitAll => {
                if let Some(rex) = rex {
                    rex.close_all();
                }
                return Ok(());
            }
            Action::Refresh => refresh = true,
            Action::Copy(text) => {
                clipboard::copy(&text);
                app.notice = Some(format!(" コピーしました: {text}"));
                dirty = true;
            }
            Action::Open(target) => {
                app.search.visit(&target.path);
                let location = rex::location(&target.path, target.line);
                match rex {
                    Some(rex) => {
                        rex.watch(&target.path);
                        let result = if target.below {
                            rex.open_below(&location, target.focus)
                        } else {
                            rex.open(&location, target.focus)
                        };
                        if let Err(error) = result {
                            app.notice =
                                Some(format!(" 開けません: {error:#}").replace('\n', " "));
                        }
                        dirty = true;
                    }
                    None => {
                        run_inline(screen, cwd, &[OsStr::new(rex::EDITOR), &location], app)?;
                        refresh = true;
                    }
                }
            }
            Action::Reload => {
                let reloaded = rex.as_mut().is_some_and(Rex::reload_all);
                app.notice = Some(if reloaded {
                    " Helix を読み直しました".to_string()
                } else {
                    " 読み直す Helix のペインがありません".to_string()
                });
                dirty = true;
            }
            Action::Diff => {
                let command = rex::DIFF.map(OsStr::new);
                refresh |= run_tool(screen, rex.as_ref(), cwd, "diff", &command, app)?;
                dirty = true;
            }
            Action::Preview(path) => {
                dirty = true;
                let name = preview::pane(&path);
                let state = match rex {
                    Some(rex) => match rex.preview_state(name, &path) {
                        Ok(Some(state)) => Some(state),
                        Ok(None) => continue,
                        Err(error) => {
                            app.notice = Some(format!(" プレビューを開けません: {error:#}"));
                            continue;
                        }
                    },
                    None => None,
                };
                let exe = std::env::current_exe().context("krug の場所を取得できません")?;
                let command = match &state {
                    Some(state) => vec![exe.into_os_string(), preview::FLAG.into(), state.into()],
                    None => preview::arguments(&path, false),
                };
                let command: Vec<&OsStr> = command.iter().map(OsString::as_os_str).collect();
                refresh |= run_tool(screen, rex.as_ref(), cwd, name, &command, app)?;
            }
        }
        if app.tick() {
            dirty = true;
        }
        if refresh {
            app.refresh();
            git.request();
            refreshed_at = Instant::now();
            dirty = true;
        }
        let mut loaded = false;
        if let Ok(status) = rx.try_recv() {
            git.pending = false;
            if let Some(status) = status {
                if let Some(rex) = rex {
                    rex.watch_changes(status.changed_files());
                    loaded = true;
                }
                app.set_git(status);
                dirty = true;
            }
        }
        if (refresh || loaded) && rex.as_mut().is_some_and(Rex::sync) {
            app.notice = Some(UNSAVED.to_string());
            dirty = true;
        }
    }
}

fn run_inline(screen: &mut Screen, cwd: &Path, command: &[&OsStr], app: &mut App) -> Result<()> {
    screen.leave();
    let status = Command::new(command[0])
        .args(&command[1..])
        .current_dir(cwd)
        .status();
    *screen = Screen::enter()?;
    if let Err(error) = status {
        let program = command[0].to_string_lossy();
        app.notice = Some(format!(" {program} を起動できません: {error}"));
    }
    Ok(())
}

fn run_tool(
    screen: &mut Screen,
    rex: Option<&Rex>,
    cwd: &Path,
    name: &str,
    command: &[&OsStr],
    app: &mut App,
) -> Result<bool> {
    let Some(rex) = rex else {
        run_inline(screen, cwd, command, app)?;
        return Ok(true);
    };
    if let Err(error) = rex.run_below(name, command) {
        let program = command[0].to_string_lossy();
        app.notice = Some(format!(" {program} を開けません: {error:#}").replace('\n', " "));
    }
    Ok(false)
}
