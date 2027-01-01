use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use std::path::{Path, PathBuf};

use crate::app::{App, Drag, Prompt};
use crate::git::{Kind, Stage};
use crate::icons;
use crate::input::Input;
use crate::search::{Hit, Mode};
use crate::tree::Row;

const BADGE_WIDTH: u16 = 3;

const HELP: &[(&str, &str)] = &[
    ("", "移動"),
    ("j / k", "上下に移動（↑ ↓ も可）"),
    ("h / l", "フォルダを閉じる / 開く（← → も可）"),
    ("g g / G", "先頭 / 末尾へ"),
    ("PageUp/Down", "1 画面ぶん移動"),
    ("", "開く"),
    ("Enter", "開く（フォーカスはツリーに残す） / フォルダを開閉"),
    ("S-Enter / o", "下のペインに開いて移動"),
    ("m", "Markdown / OpenAPI / 画像をプレビュー"),
    ("クリック", "開く（フォーカスはツリーに残す）"),
    ("ドラッグ", "フォルダへ移動（離すと確認が出る）"),
    ("", "検索"),
    ("s / /", "ファイル名で検索"),
    ("S", "ファイルの内容を検索"),
    ("↑", "検索中、結果の先頭で押すと検索履歴"),
    ("C-e", "検索履歴の一覧で、履歴を Helix で編集"),
    ("g o", "最近開いたファイルの一覧"),
    ("g c", "git の変更ファイル一覧"),
    ("C-s", "変更ファイル一覧で、ステージ / ステージ解除"),
    ("C-d", "変更ファイル一覧で、変更を破棄（確認あり）"),
    ("g D", "leaf で差分を見る"),
    ("g r", "Helix で開いているファイルを読み直す"),
    ("", "選択"),
    ("Space", "選択 / 解除して下へ"),
    ("v", "範囲選択の開始 / 終了"),
    ("Esc", "選択を解除（選択がなければコピー・切り取りを取消）"),
    ("", "ファイル操作（選択があれば全部に適用）"),
    ("a", "新規作成（末尾に / でフォルダ）"),
    ("r", "名前の変更"),
    ("d / D", "ゴミ箱へ移動 / 完全に削除"),
    ("y / x", "コピー / 切り取り"),
    ("p", "貼り付け"),
    ("Y / X", "コピー・切り取りを取消"),
    ("", "パスをコピー"),
    ("c c", "パス"),
    ("c d", "親フォルダのパス"),
    ("c f", "ファイル名"),
    ("c n", "拡張子なしの名前"),
    ("", "その他"),
    (".", "隠しファイルの表示切り替え"),
    ("R", "再読み込み"),
    (",", "設定ファイルを Helix で開く"),
    ("?", "この説明"),
    ("q", "終了"),
    ("Q", "Helix も閉じて終了"),
];

pub fn draw(frame: &mut Frame, app: &mut App) {
    let [header, body, footer] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(0),
        Constraint::Length(1),
    ])
    .areas(frame.area());
    app.height = body.height as usize;
    app.body_top = body.y;

    if let Some(offset) = app.help {
        let mut help = HELP.to_vec();
        let bindings = &app.keymap.bindings;
        if !bindings.is_empty() {
            help.push(("", "config.toml で足したキー"));
            help.extend(bindings.iter().map(|binding| (binding.label.as_str(), binding.command.name)));
        }
        let offset = offset.min(help.len().saturating_sub(app.height));
        app.help = Some(offset);
        let bold = Style::new().add_modifier(Modifier::BOLD);
        let dim = Style::new().fg(Color::DarkGray);
        frame.render_widget(Paragraph::new(Line::styled(" 操作の説明", bold)), header);
        for (area, (keys, text)) in lines(body).zip(help.iter().skip(offset)) {
            let line = if keys.is_empty() {
                Line::styled(format!(" {text}"), bold.fg(Color::Blue))
            } else {
                Line::from(vec![
                    Span::styled(format!("  {keys:<12}"), Style::new().fg(Color::Yellow)),
                    Span::raw(*text),
                ])
            };
            frame.render_widget(Paragraph::new(line), area);
        }
        frame.render_widget(
            Paragraph::new(Line::styled(" j/k: スクロール  それ以外のキー: 閉じる", dim)),
            footer,
        );
        return;
    }

    if app.searching {
        app.search.view.clamp(app.search.hits.len(), app.height);
        let header_line = if app.prompt.is_some() { tree_header(app) } else { search_header(app) };
        frame.render_widget(Paragraph::new(header_line), header);
        if let Some(recall) = &mut app.search.recall {
            recall.view.clamp(recall.entries.len(), app.height);
            let visible = recall.entries.iter().enumerate().skip(recall.view.offset);
            for (area, (index, entry)) in lines(body).zip(visible) {
                let style = row_style(index == recall.view.cursor);
                frame.render_widget(Paragraph::new(format!(" {entry}")).style(style), area);
            }
            let dim = Style::new().fg(Color::DarkGray);
            let keys = " 検索履歴  Enter: 検索  C-e: 編集  ↑↓: 選択  Esc: 戻る";
            frame.render_widget(Paragraph::new(Line::styled(keys, dim)), footer);
            return;
        }
        let view = &app.search.view;
        let visible = app.search.hits.iter().enumerate().skip(view.offset);
        for (area, (index, hit)) in lines(body).zip(visible) {
            let change = (app.search.mode == Mode::Changes)
                .then(|| {
                    let path = app.search.path_of(hit);
                    let is_dir = path.is_dir();
                    let stage = app.git.stage(&path).unwrap_or(Stage::Unstaged);
                    app.git.kind(&path, is_dir).map(|kind| (kind, is_dir, stage))
                })
                .flatten();
            draw_hit(frame, hit, change, index == view.cursor, area);
        }
        let footer_line = if app.prompt.is_some() { tree_footer(app) } else { search_footer(app) };
        frame.render_widget(Paragraph::new(footer_line), footer);
        return;
    }

    app.view.clamp(app.tree.rows().len(), app.height);
    frame.render_widget(Paragraph::new(tree_header(app)), header);
    let visible = app.tree.rows().iter().enumerate().skip(app.view.offset);
    for (area, (index, row)) in lines(body).zip(visible) {
        let kind = app.git.kind(&row.path, row.is_dir);
        let mark = match &app.yanked {
            Some((paths, cut)) if paths.contains(&row.path) => {
                Some(if *cut { Color::Red } else { Color::Green })
            }
            _ if app.marked.contains(&row.path) => Some(Color::Yellow),
            _ => None,
        };
        let (mark, highlighted) = match &app.drag {
            Some(Drag {
                path,
                target: Some(target),
            }) => (
                if *path == row.path { Some(Color::Magenta) } else { mark },
                *target == row.path,
            ),
            _ => (mark, index == app.view.cursor),
        };
        draw_row(frame, row, kind, mark, highlighted, area);
    }
    frame.render_widget(Paragraph::new(tree_footer(app)), footer);
}

fn lines(body: Rect) -> impl Iterator<Item = Rect> {
    (0..body.height).map(move |line| Rect {
        y: body.y + line,
        height: 1,
        ..body
    })
}

fn row_style(selected: bool) -> Style {
    if selected {
        Style::new().add_modifier(Modifier::REVERSED)
    } else {
        Style::new()
    }
}

fn draw_row(
    frame: &mut Frame,
    row: &Row,
    kind: Option<Kind>,
    mark: Option<Color>,
    selected: bool,
    area: Rect,
) {
    let mut guides = String::new();
    for ended in &row.ended {
        guides.push_str(if *ended { "  " } else { "│ " });
    }
    guides.push_str(if row.last { "└╴" } else { "├╴" });
    let (icon, icon_color) = if row.is_dir {
        icons::directory(row.expanded)
    } else {
        icons::file(&row.name)
    };
    let name_style = match kind {
        Some(kind) => Style::new().fg(kind_color(kind)),
        None => Style::new(),
    };
    let base = row_style(selected);
    let line = Line::from(vec![
        match mark {
            Some(color) => Span::styled("▌", Style::new().fg(color)),
            None => Span::raw(" "),
        },
        Span::styled(guides, Style::new().fg(Color::DarkGray)),
        Span::styled(format!("{icon} "), Style::new().fg(icon_color)),
        Span::styled(row.name.as_str(), name_style),
    ]);
    frame.render_widget(Paragraph::new(line).style(base), area);

    if let Some(kind) = kind {
        draw_badge(frame, kind, row.is_dir, base, area);
    }
}

fn draw_hit(
    frame: &mut Frame,
    hit: &Hit,
    change: Option<(Kind, bool, Stage)>,
    selected: bool,
    area: Rect,
) {
    let (directory, name) = match hit.relative.rsplit_once('/') {
        Some((directory, name)) => (directory, name),
        None => ("", hit.relative.as_str()),
    };
    let is_dir = change.is_some_and(|(_, is_dir, _)| is_dir);
    let (icon, icon_color) = if is_dir {
        icons::directory(false)
    } else {
        icons::file(name)
    };
    let name_style = match change {
        Some((kind, _, _)) => Style::new().fg(kind_color(kind)),
        None => Style::new(),
    };
    let base = row_style(selected);
    let stage = match change {
        Some((_, _, Stage::Staged)) => Span::styled("●", Style::new().fg(Color::Green)),
        Some((_, _, Stage::Partial)) => Span::styled("◐", Style::new().fg(Color::Yellow)),
        _ => Span::raw(" "),
    };
    let line = Line::from(vec![
        stage,
        Span::styled(format!("{icon} "), Style::new().fg(icon_color)),
        Span::styled(name, name_style),
        Span::styled(format!("  {directory}"), Style::new().fg(Color::DarkGray)),
    ]);
    frame.render_widget(Paragraph::new(line).style(base), area);
    if let Some((kind, _, _)) = change {
        draw_badge(frame, kind, false, base, area);
    }
}

fn draw_badge(frame: &mut Frame, kind: Kind, is_dir: bool, base: Style, area: Rect) {
    let Some(badge) = kind_badge(kind, is_dir) else {
        return;
    };
    if area.width <= BADGE_WIDTH {
        return;
    }
    let badge_area = Rect {
        x: area.x + area.width - BADGE_WIDTH,
        width: BADGE_WIDTH,
        ..area
    };
    frame.render_widget(
        Paragraph::new(Line::styled(
            format!(" {badge} "),
            Style::new().fg(kind_color(kind)),
        ))
        .style(base),
        badge_area,
    );
}

fn kind_color(kind: Kind) -> Color {
    match kind {
        Kind::Modified => Color::Yellow,
        Kind::Added | Kind::Untracked => Color::Green,
        Kind::Deleted | Kind::Conflict => Color::Red,
        Kind::Ignored => Color::DarkGray,
    }
}

fn kind_badge(kind: Kind, is_dir: bool) -> Option<&'static str> {
    match kind {
        Kind::Ignored => None,
        _ if is_dir => Some("•"),
        Kind::Modified => Some("M"),
        Kind::Added => Some("A"),
        Kind::Untracked => Some("U"),
        Kind::Deleted => Some("D"),
        Kind::Conflict => Some("!"),
    }
}

fn display_dir(root: &Path, dir: &Path) -> String {
    let shown = match dir.strip_prefix(root) {
        Ok(relative) if !relative.as_os_str().is_empty() => relative,
        _ => Path::new(root.file_name().unwrap_or(root.as_os_str())),
    };
    format!("{}/", shown.to_string_lossy())
}

fn tree_header(app: &App) -> Line<'_> {
    let root = app.tree.root();
    let bold = Style::new().add_modifier(Modifier::BOLD);
    if let Some(Drag {
        target: Some(target),
        ..
    }) = &app.drag
    {
        return Line::styled(
            format!(" 移動先: {}", display_dir(root, target)),
            bold.fg(Color::Magenta),
        );
    }
    let Some(prompt) = &app.prompt else {
        let title = root
            .file_name()
            .map_or_else(|| root.to_string_lossy(), |name| name.to_string_lossy());
        let mut spans = vec![Span::styled(format!(" {title}"), bold)];
        if !app.marked.is_empty() {
            let mode = if app.visual.is_some() { " (範囲選択中)" } else { "" };
            spans.push(Span::styled(
                format!("  {} 件選択{mode}", app.marked.len()),
                Style::new().fg(Color::Yellow),
            ));
        }
        return Line::from(spans);
    };
    let name = |paths: &[PathBuf]| match paths {
        [path] => path
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned()),
        _ => format!("{} 件", paths.len()),
    };
    match prompt {
        Prompt::Create { base, input } => {
            let base = base.strip_prefix(root).unwrap_or(base);
            let mut base = base.to_string_lossy().into_owned();
            if !base.is_empty() {
                base.push('/');
            }
            let mut spans = vec![
                Span::styled(" 新規作成: ", bold),
                Span::styled(base, Style::new().fg(Color::DarkGray)),
            ];
            spans.extend(input_spans(input));
            Line::from(spans)
        }
        Prompt::Rename { input, .. } => {
            let mut spans = vec![Span::styled(" 名前変更: ", bold)];
            spans.extend(input_spans(input));
            Line::from(spans)
        }
        Prompt::Trash { paths } => Line::styled(
            format!(" ゴミ箱へ移動しますか？ {} (y/N)", name(paths)),
            bold.fg(Color::Yellow),
        ),
        Prompt::Delete { paths } => Line::styled(
            format!(" 完全に削除しますか？ {} (y/N)", name(paths)),
            bold.fg(Color::Red),
        ),
        Prompt::Move { paths, dir } => Line::styled(
            format!(" 移動しますか？ {} → {} (y/N)", name(paths), display_dir(root, dir)),
            bold.fg(Color::Yellow),
        ),
        Prompt::Discard { path } => Line::styled(
            format!(" 変更を破棄しますか？ {} (y/N)", name(std::slice::from_ref(path))),
            bold.fg(Color::Red),
        ),
    }
}

fn input_spans(input: &Input) -> [Span<'_>; 3] {
    let (before, after) = input.split();
    let cursor_end = after.chars().next().map_or(0, char::len_utf8);
    let (cursor, rest) = after.split_at(cursor_end);
    [
        Span::raw(before),
        Span::styled(
            if cursor.is_empty() { " " } else { cursor },
            Style::new().add_modifier(Modifier::REVERSED),
        ),
        Span::raw(rest),
    ]
}

fn tree_footer(app: &App) -> Line<'_> {
    let dim = Style::new().fg(Color::DarkGray);
    match &app.prompt {
        Some(Prompt::Create { .. }) => {
            return Line::styled(" 末尾に / を付けるとフォルダ  Enter: 作成  Esc: 取消", dim)
        }
        Some(Prompt::Rename { .. }) => return Line::styled(" Enter: 変更  Esc: 取消", dim),
        Some(
            Prompt::Trash { .. }
            | Prompt::Delete { .. }
            | Prompt::Move { .. }
            | Prompt::Discard { .. },
        ) => return Line::styled(" y: 実行  それ以外のキー: 取消", dim),
        None => {}
    }
    match app.pending {
        Some('g') => return Line::styled(" g: 先頭へ  o: 最近開いたファイル  c: 変更ファイル  D: leaf で差分  r: Helix を読み直す", dim),
        Some(_) => {
            return Line::styled(" c: パス  d: フォルダのパス  f: ファイル名  n: 拡張子なしの名前", dim)
        }
        None => {}
    }
    match &app.notice {
        Some(notice) => Line::styled(notice.as_str(), Style::new().fg(Color::Yellow)),
        None => Line::styled(
            " ?: 操作の説明  s: 検索  Space: 選択  q: 終了",
            dim,
        ),
    }
}

fn search_header(app: &App) -> Line<'_> {
    let search = &app.search;
    let label = match search.mode {
        Mode::Name => " 名前検索: ",
        Mode::Content => " 内容検索: ",
        Mode::Changes => " 変更ファイル: ",
        Mode::Recent => " 最近開いたファイル: ",
    };
    let status = if search.busy {
        "  検索中…".to_string()
    } else {
        format!("  {} 件", search.hits.len())
    };
    Line::from(vec![
        Span::styled(label, Style::new().add_modifier(Modifier::BOLD)),
        Span::raw(search.query.as_str()),
        Span::raw("█"),
        Span::styled(status, Style::new().fg(Color::DarkGray)),
    ])
}

fn search_footer(app: &App) -> Line<'_> {
    let search = &app.search;
    if let Some(error) = &search.error {
        return Line::styled(format!(" {error}"), Style::new().fg(Color::Red));
    }
    if let Some(notice) = &app.notice {
        return Line::styled(notice.as_str(), Style::new().fg(Color::Yellow));
    }
    match search.selected() {
        Some(Hit {
            line: Some(line),
            text,
            ..
        }) => Line::from(vec![
            Span::styled(format!(" {line}: "), Style::new().fg(Color::DarkGray)),
            Span::raw(text.as_str()),
        ]),
        _ => Line::styled(
            match search.mode {
                Mode::Changes => " Enter: 開く  C-s: ステージ / 解除  C-d: 変更を破棄  Esc: 戻る",
                Mode::Recent => " Enter: 開く  S-Enter: 下に開く  ↑↓: 選択  Esc: 戻る",
                _ => " Enter: 開く  S-Enter: 下に開く  ↑↓: 選択（先頭で ↑: 履歴）  Esc: 戻る",
            },
            Style::new().fg(Color::DarkGray),
        ),
    }
}

#[cfg(test)]
mod tests {
    use ratatui::backend::TestBackend;
    use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use ratatui::Terminal;

    use super::*;
    use crate::tree::tests::fixture;
    use crate::tree::Tree;

    fn render(app: &mut App) -> Vec<String> {
        let mut terminal = Terminal::new(TestBackend::new(30, 7)).unwrap();
        terminal.draw(|frame| draw(frame, app)).unwrap();
        terminal
            .backend()
            .buffer()
            .content
            .chunks(30)
            .map(|cells| {
                let line: String = cells.iter().map(|cell| cell.symbol()).collect();
                line.trim_end().to_string()
            })
            .collect()
    }

    fn press(app: &mut App, code: KeyCode) {
        app.handle_key(KeyEvent::new(code, KeyModifiers::NONE));
    }

    #[test]
    fn renders_guides_icons_and_records_the_viewport() {
        let mut app = App::new(Tree::new(fixture("render")));
        let lines = render(&mut app);
        assert!(lines[0].starts_with(" krug-test-"));
        assert_eq!(
            lines[1..5],
            [
                " ├╴\u{f15c} A.txt",
                " ├╴\u{f15c} b.txt",
                " ├╴\u{f07b} Docs",
                " └╴\u{f07b} src"
            ]
        );
        assert_eq!((app.height, app.body_top), (5, 1));

        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Enter);
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Enter);
        press(&mut app, KeyCode::End);
        let lines = render(&mut app);
        assert_eq!(
            lines[3..6],
            [
                " └╴\u{f07c} src",
                "   ├╴\u{f07b} deep",
                "   └╴\u{e7a8} main.rs"
            ]
        );
    }

    #[test]
    fn renders_search_results() {
        let mut app = App::new(Tree::new(fixture("render-search")));
        press(&mut app, KeyCode::Char('S'));
        press(&mut app, KeyCode::Char('a'));
        app.search.busy = false;
        app.search.hits = vec![Hit {
            relative: "src/main.rs".to_string(),
            line: Some(12),
            text: "fn main() {".to_string(),
        }];
        let lines = render(&mut app);
        assert_eq!(lines[0].replace(' ', ""), "内容検索:a█1件");
        assert_eq!(lines[1], " \u{e7a8} main.rs  src");
        assert_eq!(lines[6], " 12: fn main() {");
    }
}
