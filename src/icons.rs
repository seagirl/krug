use ratatui::style::Color;

pub fn directory(expanded: bool) -> (&'static str, Color) {
    if expanded {
        ("\u{f07c}", Color::Blue)
    } else {
        ("\u{f07b}", Color::Blue)
    }
}

pub fn file(name: &str) -> (&'static str, Color) {
    let name = name.to_lowercase();
    match name.as_str() {
        "dockerfile" | ".dockerignore" | "docker-compose.yml" | "docker-compose.yaml"
        | "compose.yml" | "compose.yaml" => return ("\u{f308}", Color::Blue),
        ".gitignore" | ".gitattributes" | ".gitmodules" | ".gitkeep" => {
            return ("\u{e702}", Color::Red)
        }
        "makefile" | "justfile" => return ("\u{e615}", Color::Gray),
        "license" | "licence" => return ("\u{f15c}", Color::Yellow),
        "package-lock.json" => return ("\u{f023}", Color::DarkGray),
        _ => {}
    }
    let extension = name.rsplit_once('.').map_or("", |(_, extension)| extension);
    match extension {
        "rs" => ("\u{e7a8}", Color::LightRed),
        "toml" | "ini" | "conf" | "cfg" | "env" => ("\u{e615}", Color::Gray),
        "yml" | "yaml" => ("\u{e615}", Color::LightMagenta),
        "json" | "jsonc" => ("\u{e60b}", Color::Yellow),
        "md" | "markdown" | "mdx" => ("\u{f48a}", Color::LightBlue),
        "js" | "mjs" | "cjs" => ("\u{e60c}", Color::Yellow),
        "ts" | "mts" | "cts" => ("\u{e628}", Color::Blue),
        "jsx" | "tsx" => ("\u{e7ba}", Color::Cyan),
        "html" | "htm" => ("\u{e736}", Color::LightRed),
        "css" | "scss" | "sass" | "less" => ("\u{e749}", Color::Blue),
        "py" => ("\u{e73c}", Color::Yellow),
        "rb" => ("\u{e739}", Color::Red),
        "go" => ("\u{e627}", Color::Cyan),
        "pl" | "pm" | "t" | "psgi" => ("\u{e769}", Color::Blue),
        "sh" | "bash" | "zsh" | "fish" => ("\u{f489}", Color::Green),
        "swift" => ("\u{e755}", Color::LightRed),
        "c" => ("\u{e61e}", Color::Blue),
        "cpp" | "cc" | "cxx" | "m" | "mm" => ("\u{e61d}", Color::Blue),
        "h" | "hpp" => ("\u{f0fd}", Color::Magenta),
        "java" => ("\u{e738}", Color::Red),
        "kt" | "kts" => ("\u{e634}", Color::Magenta),
        "php" => ("\u{e73d}", Color::Magenta),
        "lua" => ("\u{e620}", Color::Blue),
        "vue" => ("\u{e6a0}", Color::Green),
        "sql" | "sqlite" | "db" => ("\u{f1c0}", Color::Gray),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "ico" | "bmp" | "heic" => {
            ("\u{f1c5}", Color::Magenta)
        }
        "svg" => ("\u{f1c5}", Color::Yellow),
        "pdf" => ("\u{f1c1}", Color::Red),
        "zip" | "gz" | "tgz" | "tar" | "bz2" | "xz" | "7z" => ("\u{f410}", Color::Yellow),
        "txt" | "log" => ("\u{f15c}", Color::Gray),
        "lock" => ("\u{f023}", Color::DarkGray),
        _ => ("\u{f15b}", Color::Gray),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_icons_by_name_then_extension() {
        assert_eq!(file("main.rs").0, "\u{e7a8}");
        assert_eq!(file("Dockerfile").0, "\u{f308}");
        assert_eq!(file("Cargo.lock").0, "\u{f023}");
        assert_eq!(file("README.MD").0, "\u{f48a}");
        assert_eq!(file("noextension").0, "\u{f15b}");
        assert_ne!(directory(true).0, directory(false).0);
    }
}
