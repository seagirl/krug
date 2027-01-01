use std::io::Write;
use std::path::{Path, PathBuf};

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

const MODIFIERS: KeyModifiers = KeyModifiers::CONTROL
    .union(KeyModifiers::SHIFT)
    .union(KeyModifiers::ALT)
    .union(KeyModifiers::SUPER);

const TEMPLATE: &str = r#"[keys]
# Cmd-S-f = "search_content"
# Cmd-j = "down"
# Cmd-k = "up"
"#;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Scope {
    Tree,
    Everywhere,
    Search,
}

#[derive(Debug, PartialEq)]
pub struct Command {
    pub name: &'static str,
    pub keys: &'static [(KeyCode, KeyModifiers)],
    pub scope: Scope,
}

const fn plain(c: char) -> (KeyCode, KeyModifiers) {
    (KeyCode::Char(c), KeyModifiers::NONE)
}

const fn code(code: KeyCode) -> (KeyCode, KeyModifiers) {
    (code, KeyModifiers::NONE)
}

const fn command(
    name: &'static str,
    scope: Scope,
    keys: &'static [(KeyCode, KeyModifiers)],
) -> Command {
    Command { name, keys, scope }
}

static COMMANDS: &[Command] = &[
    command("down", Scope::Everywhere, &[code(KeyCode::Down)]),
    command("up", Scope::Everywhere, &[code(KeyCode::Up)]),
    command("page_down", Scope::Everywhere, &[code(KeyCode::PageDown)]),
    command("page_up", Scope::Everywhere, &[code(KeyCode::PageUp)]),
    command("collapse", Scope::Tree, &[code(KeyCode::Left)]),
    command("expand", Scope::Tree, &[code(KeyCode::Right)]),
    command("top", Scope::Tree, &[code(KeyCode::Home)]),
    command("bottom", Scope::Tree, &[code(KeyCode::End)]),
    command("open", Scope::Everywhere, &[code(KeyCode::Enter)]),
    command("open_below", Scope::Everywhere, &[(KeyCode::Enter, KeyModifiers::SHIFT)]),
    command("preview", Scope::Tree, &[plain('m')]),
    command("search", Scope::Search, &[plain('s')]),
    command("search_content", Scope::Search, &[plain('S')]),
    command("changes", Scope::Search, &[plain('g'), plain('c')]),
    command("recent", Scope::Search, &[plain('g'), plain('o')]),
    command("stage", Scope::Everywhere, &[(KeyCode::Char('s'), KeyModifiers::CONTROL)]),
    command("discard", Scope::Everywhere, &[(KeyCode::Char('d'), KeyModifiers::CONTROL)]),
    command("diff", Scope::Tree, &[plain('g'), plain('D')]),
    command("reload_helix", Scope::Tree, &[plain('g'), plain('r')]),
    command("select", Scope::Tree, &[plain(' ')]),
    command("select_range", Scope::Tree, &[plain('v')]),
    command("create", Scope::Tree, &[plain('a')]),
    command("rename", Scope::Tree, &[plain('r')]),
    command("trash", Scope::Tree, &[plain('d')]),
    command("delete", Scope::Tree, &[plain('D')]),
    command("copy", Scope::Tree, &[plain('y')]),
    command("cut", Scope::Tree, &[plain('x')]),
    command("paste", Scope::Tree, &[plain('p')]),
    command("cancel_copy", Scope::Tree, &[plain('Y')]),
    command("copy_path", Scope::Tree, &[plain('c'), plain('c')]),
    command("copy_dir_path", Scope::Tree, &[plain('c'), plain('d')]),
    command("copy_file_name", Scope::Tree, &[plain('c'), plain('f')]),
    command("copy_stem", Scope::Tree, &[plain('c'), plain('n')]),
    command("toggle_hidden", Scope::Tree, &[plain('.')]),
    command("refresh", Scope::Tree, &[plain('R')]),
    command("config", Scope::Tree, &[plain(',')]),
    command("help", Scope::Tree, &[plain('?')]),
    command("quit", Scope::Tree, &[plain('q')]),
    command("quit_all", Scope::Tree, &[plain('Q')]),
];

pub struct Binding {
    pub label: String,
    pub command: &'static Command,
    key: (KeyCode, KeyModifiers),
}

#[derive(Default)]
pub struct Keymap {
    pub bindings: Vec<Binding>,
}

impl Keymap {
    pub fn load() -> Result<Self, String> {
        let Some(path) = config_file() else {
            return Ok(Self::default());
        };
        match std::fs::read_to_string(path) {
            Ok(text) => Self::parse(&text),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error.to_string()),
        }
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        let table: toml::Table = text
            .parse()
            .map_err(|error: toml::de::Error| error.to_string().replace('\n', " "))?;
        if let Some(name) = table.keys().find(|name| *name != "keys") {
            return Err(format!("不明な項目です: {name}"));
        }
        let Some(keys) = table.get("keys") else {
            return Ok(Self::default());
        };
        let keys = keys.as_table().ok_or("keys は [keys] の形で書いてください")?;
        let mut bindings: Vec<Binding> = Vec::new();
        for (label, name) in keys {
            let key = parse_key(label).ok_or_else(|| format!("不明なキーです: {label}"))?;
            let name = name.as_str().ok_or_else(|| format!("操作名は文字列で書いてください: {label}"))?;
            let command = COMMANDS
                .iter()
                .find(|command| command.name == name)
                .ok_or_else(|| format!("不明な操作です: {name}"))?;
            if let Some(other) = bindings.iter().find(|binding| binding.key == key) {
                return Err(format!("同じキーが重複しています: {} と {label}", other.label));
            }
            bindings.push(Binding {
                label: label.clone(),
                command,
                key,
            });
        }
        Ok(Self { bindings })
    }

    pub fn find(&self, key: &KeyEvent) -> Option<&'static Command> {
        let key = normalize(key.code, key.modifiers);
        self.bindings
            .iter()
            .find(|binding| binding.key == key)
            .map(|binding| binding.command)
    }
}

pub fn prepare_config() -> Result<PathBuf, String> {
    let path = config_file().ok_or("HOME が未設定です")?;
    create_template(&path).map_err(|error| error.to_string())?;
    Ok(path)
}

fn create_template(path: &Path) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    match std::fs::File::create_new(path) {
        Ok(mut file) => file.write_all(TEMPLATE.as_bytes()),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(error),
    }
}

fn config_file() -> Option<PathBuf> {
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".config")))?;
    Some(config.join("krug/config.toml"))
}

fn normalize(code: KeyCode, modifiers: KeyModifiers) -> (KeyCode, KeyModifiers) {
    let modifiers = modifiers & MODIFIERS;
    match code {
        KeyCode::Char(c) if c.is_ascii_uppercase() => (code, modifiers | KeyModifiers::SHIFT),
        KeyCode::Char(c) if c.is_ascii_lowercase() && modifiers.contains(KeyModifiers::SHIFT) => {
            (KeyCode::Char(c.to_ascii_uppercase()), modifiers)
        }
        KeyCode::BackTab => (KeyCode::Tab, modifiers | KeyModifiers::SHIFT),
        _ => (code, modifiers),
    }
}

fn parse_key(label: &str) -> Option<(KeyCode, KeyModifiers)> {
    let mut modifiers = KeyModifiers::NONE;
    let mut rest = label;
    while let Some((prefix, after)) = rest.split_once('-').filter(|(_, after)| !after.is_empty()) {
        modifiers |= match prefix {
            "Cmd" | "Meta" | "Win" => KeyModifiers::SUPER,
            "C" => KeyModifiers::CONTROL,
            "A" => KeyModifiers::ALT,
            "S" => KeyModifiers::SHIFT,
            _ => return None,
        };
        rest = after;
    }
    let mut chars = rest.chars();
    let code = match (chars.next()?, chars.next()) {
        (c, None) => KeyCode::Char(c),
        _ => match rest {
            "space" => KeyCode::Char(' '),
            "ret" => KeyCode::Enter,
            "tab" => KeyCode::Tab,
            "esc" => KeyCode::Esc,
            "backspace" => KeyCode::Backspace,
            "del" => KeyCode::Delete,
            "left" => KeyCode::Left,
            "right" => KeyCode::Right,
            "up" => KeyCode::Up,
            "down" => KeyCode::Down,
            "home" => KeyCode::Home,
            "end" => KeyCode::End,
            "pageup" => KeyCode::PageUp,
            "pagedown" => KeyCode::PageDown,
            _ => KeyCode::F(rest.strip_prefix('F')?.parse().ok()?),
        },
    };
    Some(normalize(code, modifiers))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::tests::fixture;

    fn name(keymap: &Keymap, code: KeyCode, modifiers: KeyModifiers) -> Option<&'static str> {
        keymap.find(&KeyEvent::new(code, modifiers)).map(|command| command.name)
    }

    #[test]
    fn binds_keys_written_like_helix() {
        let keymap = Keymap::parse(
            "[keys]\nCmd-f = \"search\"\nCmd-S-f = \"search_content\"\n\"C--\" = \"top\"\nF5 = \"refresh\"\nCmd-S-ret = \"open_below\"\n",
        )
        .unwrap();
        let (command, shift) = (KeyModifiers::SUPER, KeyModifiers::SHIFT);
        assert_eq!(name(&keymap, KeyCode::Char('f'), command), Some("search"));
        for code in ['f', 'F'] {
            assert_eq!(name(&keymap, KeyCode::Char(code), command | shift), Some("search_content"));
        }
        assert_eq!(name(&keymap, KeyCode::Char('-'), KeyModifiers::CONTROL), Some("top"));
        assert_eq!(name(&keymap, KeyCode::F(5), KeyModifiers::NONE), Some("refresh"));
        assert_eq!(name(&keymap, KeyCode::Enter, command | shift), Some("open_below"));
        assert_eq!(name(&keymap, KeyCode::Char('f'), KeyModifiers::NONE), None);
        assert!(Keymap::parse("").unwrap().bindings.is_empty());
    }

    #[test]
    fn creates_a_valid_template_without_overwriting() {
        let path = fixture("config").join("krug/config.toml");
        create_template(&path).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), TEMPLATE);
        assert!(Keymap::parse(TEMPLATE).unwrap().bindings.is_empty());
        assert_eq!(Keymap::parse(&TEMPLATE.replace("# ", "")).unwrap().bindings.len(), 3);
        std::fs::write(&path, "[keys]\n").unwrap();
        create_template(&path).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "[keys]\n");
    }

    #[test]
    fn reports_mistakes() {
        for (text, expected) in [
            ("[keys]\nCmd-f = \"serch\"", "不明な操作です: serch"),
            ("[keys]\nCtrl-f = \"search\"", "不明なキーです: Ctrl-f"),
            ("[key]\nCmd-f = \"search\"", "不明な項目です: key"),
            ("[keys]\nCmd-F = \"up\"\nCmd-S-f = \"down\"", "同じキーが重複しています: Cmd-F と Cmd-S-f"),
        ] {
            assert_eq!(Keymap::parse(text).err().unwrap(), expected);
        }
        assert!(Keymap::parse("[keys").is_err());
    }
}
