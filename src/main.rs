mod app;
mod clipboard;
mod git;
mod icons;
mod input;
mod list;
mod ops;
mod rex;
mod search;
mod tree;
mod ui;

use std::ffi::OsStr;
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

use crate::app::{Action, App};
use crate::git::GitStatus;
use crate::rex::Rex;
use crate::tree::Tree;

const POLL_INTERVAL: Duration = Duration::from_millis(100);
const REFRESH_INTERVAL: Duration = Duration::from_secs(5);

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
    let root = match std::env::args_os().nth(1) {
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
                Event::Resize(_, _) => Action::Redraw,
                _ => Action::Ignored,
            }
        } else if refreshed_at.elapsed() >= REFRESH_INTERVAL {
            Action::Refresh
        } else {
            Action::Ignored
        };

        let mut refresh = false;
        match action {
            Action::Ignored => {}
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
                let location = rex::location(&target.path, target.line);
                match rex {
                    Some(rex) => {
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
                        run_inline(screen, cwd, rex::EDITOR, &location, app)?;
                        refresh = true;
                    }
                }
            }
            Action::Diff => match rex {
                Some(rex) => {
                    if let Err(error) = rex.diff() {
                        app.notice =
                            Some(format!(" leaf を開けません: {error:#}").replace('\n', " "));
                    }
                    dirty = true;
                }
                None => {
                    run_inline(screen, cwd, rex::DIFF[0], OsStr::new(rex::DIFF[1]), app)?;
                    refresh = true;
                }
            },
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
        if let Ok(status) = rx.try_recv() {
            git.pending = false;
            if let Some(status) = status {
                app.set_git(status);
                dirty = true;
            }
        }
    }
}

fn run_inline(
    screen: &mut Screen,
    cwd: &Path,
    program: &str,
    arg: &OsStr,
    app: &mut App,
) -> Result<()> {
    screen.leave();
    let status = Command::new(program).arg(arg).current_dir(cwd).status();
    *screen = Screen::enter()?;
    if let Err(error) = status {
        app.notice = Some(format!(" {program} を起動できません: {error}"));
    }
    Ok(())
}
