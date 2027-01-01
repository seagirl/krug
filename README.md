# NAME

krug - Rex のペインと連携するツリー型ファイラ

# SYNOPSIS

        % krug
        % krug ~/src/my-project

# DESCRIPTION

krug はターミナルで動くツリー型のファイラです。<br />
Rex のペインと連携し、左にツリー、右に [Helix](https://helix-editor.com) という VSCode のような配置でコードを読み書きできます。

- ツリーを開閉しながらファイルを選び、右のペインの Helix で開く
- Shift+Enter で Helix のペインを下に増やしていく
- ファイル名検索、内容検索、git の変更ファイル一覧
- 新規作成、名前の変更、削除、コピー、移動

といった特徴があります。<br />
<br />
Rex の外で起動した場合は、その場で Helix を開き、終了するとツリーに戻ります。

## 必要なもの

- macOS（Homebrew で入れる場合は Apple Silicon の Mac）
- [Nerd Font](https://www.nerdfonts.com)（アイコンの表示）
- [Helix](https://helix-editor.com)（`hx`。Homebrew で入れる場合は一緒に入ります）
- [ripgrep](https://github.com/BurntSushi/ripgrep)（`rg`、検索。同上）
- git（変更状態の表示）
- leaf（`g D` の差分表示、任意）
- [mdroll](https://github.com/tokuhirom/mdroll) か [glow](https://github.com/charmbracelet/glow)（`m` の Markdown プレビュー、任意。両方あれば mdroll を使う。画像のプレビューは mdroll のみ。mdroll は `PATH` か krug の実行ファイルと同じ場所から探す）
- [openapi-tui](https://github.com/zaghaghi/openapi-tui)（`m` の OpenAPI プレビュー、任意）
- `trash` コマンド（任意。なければ `~/.Trash` へ直接移動します）

## インストール

Homebrew で入れるのが簡単です。ビルド済みのバイナリが入ります。

        % brew install seagirl/tap/krug

更新は次のとおりです。

        % brew upgrade krug

ソースからビルドする場合は Rust が必要です。

        % cargo install --git https://github.com/seagirl/krug

もしくは

        % git clone https://github.com/seagirl/krug.git
        % cd krug
        % cargo build --release
        % cp target/release/krug /usr/local/bin/

## 起動

引数にフォルダを渡すとそこをルートにします。省略するとカレントディレクトリです。

        % krug [DIR]

## Rex との連携

Rex のペインの中で起動すると、ファイルを開く操作が Rex のペイン操作になります。

- Enter で開くと、ツリーの右に Helix のペインを作ります。2 回目以降は同じ Helix にファイルを送ります
- Shift+Enter で開くと、Helix の下に新しいペインを作ります
- Enter かクリックで開いた場合、フォーカスはツリーに残ります。Shift+Enter では新しいペインに移ります
- krug を再起動しても、残っている Helix のペインをそのまま使います
- そのペインで Helix 以外（シェルなど）が動いているときは、文字を送らずに新しい Helix のペインを作ります
- `Q` で終了すると、krug が開いた Helix もまとめて閉じます

## キー操作

`?` を押すと、同じ一覧を画面に表示します。

### 移動

| キー | 動作 |
|---|---|
| `j` / `k` | 上下に移動（`↑` `↓` も可） |
| `h` / `l` | フォルダを閉じる / 開く（`←` `→` も可） |
| `g g` / `G` | 先頭 / 末尾へ |
| `PageUp` / `PageDown` | 1 画面ぶん移動 |

### 開く

| キー | 動作 |
|---|---|
| `Enter` | ファイルを開く（フォーカスはツリーに残す） / フォルダを開閉 |
| `Shift+Enter` / `o` | 下のペインに開き、フォーカスを移す |
| `m` | Markdown をプレビュー（Helix の下のペインに開く。mdroll があれば mdroll、なければ glow）。OpenAPI 3 の定義（`openapi:` で始まる YAML / JSON）は openapi-tui で開く。画像（PNG / JPEG / GIF / WebP / SVG）は mdroll で表示する。SVG 以外の画像は `Enter` やクリックでも同じプレビューになる（SVG はテキストなので Helix で開く） |
| クリック | 開く（フォーカスはツリーに残す） |
| ドラッグ | フォルダへ移動（離すと確認が出ます。選択中のものはまとめて移動） |

### 検索

| キー | 動作 |
|---|---|
| `s` / `/` | ファイル名で検索 |
| `S` | ファイルの内容を検索 |
| `g o` | 最近開いたファイルの一覧（新しい順。1 つ前に開いたファイルにカーソルが合う） |
| `g c` | git の変更ファイル一覧 |
| `Ctrl+s` | 変更ファイル一覧で、ステージ / ステージ解除 |
| `Ctrl+d` | 変更ファイル一覧で、変更を破棄して最後のコミットの内容に戻す（確認が出ます） |
| `g D` | leaf で差分を見る |
| `g r` | Helix で開いているファイルをディスクから読み直す（`:reload-all`）。未保存の編集は捨てられる |

検索中は文字を打つと絞り込み、`Enter` で開き、`Esc` でツリーに戻ります。内容検索と変更ファイル一覧は、ファイルを開いても一覧のまま残ります。

変更ファイル一覧では、ステージ済みのファイルに `●`、一部だけステージ済みのファイルに `◐` が付きます。新しく作ったファイルは `Ctrl+d` では破棄できないので、ツリーで削除してください。

最近開いたファイルは `~/.local/state/krug/recent-files` に新しいものから 300 件まで記録し、起動したフォルダの下にあるものだけを一覧に出します。

#### 検索履歴

ファイル名検索と内容検索では、結果の先頭で `↑` を押すと検索履歴が出ます。`↑` `↓` で選んで `Enter` で検索し、`Esc` で元の検索に戻ります。

打っている途中の文字は残さず、結果へ移動したとき、ファイルを開いたとき、検索を抜けたとき、フォーカスが外れたときなどに、結果のあった検索語を記録します。

履歴は `~/.local/state/krug`（`XDG_STATE_HOME` があればその下の `krug`）に、1 行 1 件のテキストで保存します。それぞれ新しいものから 100 件までで、どのフォルダで起動しても共通です。履歴の一覧で `Ctrl+e` を押すと、そのファイルを Helix で開いて編集できます。全部消したいときはファイルを削除してください。

| ファイル | 内容 |
|---|---|
| `name-history` | ファイル名検索（`s` / `/`）の履歴 |
| `content-history` | 内容検索（`S`）の履歴 |

### 選択

| キー | 動作 |
|---|---|
| `Space` | 選択 / 解除して下へ |
| `v` | 範囲選択の開始 / 終了 |
| `Esc` | 選択を解除（選択がなければコピー・切り取りを取消） |

### ファイル操作

選択があれば、選択したもの全部に適用します。

| キー | 動作 |
|---|---|
| `a` | 新規作成（末尾に `/` を付けるとフォルダ） |
| `r` | 名前の変更 |
| `d` / `D` | ゴミ箱へ移動 / 完全に削除 |
| `y` / `x` | コピー / 切り取り |
| `p` | 貼り付け（同名があれば `name_1` のように番号を付けます） |
| `Y` / `X` | コピー・切り取りを取消 |

### パスをコピー

| キー | 動作 |
|---|---|
| `c c` | パス |
| `c d` | 親フォルダのパス |
| `c f` | ファイル名 |
| `c n` | 拡張子なしの名前 |

### その他

| キー | 動作 |
|---|---|
| `.` | 隠しファイルの表示切り替え |
| `R` | 再読み込み |
| `,` | 設定ファイルを Helix で開く（なければ作る） |
| `?` | 操作の説明 |
| `q` | 終了 |
| `Q` | Helix も閉じて終了 |

## 自動の読み直し

git の差分があるファイルか、krug から開いたファイルが書き換えられると、Helix に読み直し（`:reload-all`）を自動で送ります。差分がなくなったとき（コミットや取り消し）も同じです。確認は5秒ごとと、krug にフォーカスが移ったときです。

Helix のペインの表示を `rex capture` で読み取り、次のときは送りません。

- 未保存の編集がある（ステータス行に `[+]`）: 読み直さずに krug の下の行で知らせます。ディスク側を採るなら `g r`、自分の編集を採るなら Helix で `:w!` です
- インサートモード・セレクトモード・コマンド入力中: ノーマルモードに戻るまで待ちます

判定に使うのは画面に出ているステータス行だけです。Helix の中で裏に回っているファイルの未保存の編集は検出できず、読み直しで失われます。

## キーバインドの追加

`~/.config/krug/config.toml`（`XDG_CONFIG_HOME` があればその下の `krug/config.toml`）に書くと、キーを足せます。krug で `,` を押すと、このファイルを Helix で開きます（なければ例を入れて作ります）。元のキーもそのまま使えます。変更は krug を起動し直すと反映されます。

`Cmd` と組み合わせたキーは、日本語 IME がかなのままでも使えます。ただし、ターミナルや macOS が先に使うキーは krug まで届きません。

        [keys]
        Cmd-S-f = "search_content"
        Cmd-j = "down"
        Cmd-k = "up"

キーの書き方は Helix と同じです。

- 修飾キーは `Cmd-`、`C-`（Ctrl）、`A-`（Alt）、`S-`（Shift）
- 特殊キーは `ret`、`space`、`tab`、`esc`、`backspace`、`del`、`left`、`right`、`up`、`down`、`home`、`end`、`pageup`、`pagedown`、`F1` など
- 記号を含むキーは `"Cmd-."` のように引用符で囲む

| 操作名 | 元のキー |
|---|---|
| `down` / `up` | `j` / `k` |
| `page_down` / `page_up` | `PageDown` / `PageUp` |
| `collapse` / `expand` | `h` / `l` |
| `top` / `bottom` | `g g` / `G` |
| `open` / `open_below` | `Enter` / `Shift+Enter` |
| `preview` | `m` |
| `search` / `search_content` | `s` / `S` |
| `changes` / `diff` / `reload_helix` | `g c` / `g D` / `g r` |
| `recent` | `g o` |
| `stage` / `discard` | `Ctrl+s` / `Ctrl+d`（変更ファイル一覧） |
| `select` / `select_range` | `Space` / `v` |
| `create` / `rename` | `a` / `r` |
| `trash` / `delete` | `d` / `D` |
| `copy` / `cut` / `paste` / `cancel_copy` | `y` / `x` / `p` / `Y` |
| `copy_path` / `copy_dir_path` / `copy_file_name` / `copy_stem` | `c c` / `c d` / `c f` / `c n` |
| `toggle_hidden` / `refresh` | `.` / `R` |
| `config` / `help` | `,` / `?` |
| `quit` / `quit_all` | `q` / `Q` |

検索中に使えるのは、移動（`down` `up` `page_down` `page_up`）、`open` `open_below`、`search` `search_content` `changes` です。

## 表示

ファイル名は git の状態で色が変わり、右端に印が付きます。

| 印 | 状態 |
|---|---|
| `M` | 変更あり |
| `A` | 追加 |
| `U` | 未追跡 |
| `D` | 削除 |
| `!` | 競合 |
| `•` | 中に変更のあるフォルダ |

# LICENSE

Copyright (C) Takuho Yoshizu.

This software is free software; you can redistribute it and/or modify
it under the same terms as Perl itself.

# AUTHOR

Takuho Yoshizu <yoshizu@s2factory.co.jp>
