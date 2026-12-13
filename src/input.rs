use ratatui::crossterm::event::KeyCode;

#[derive(Default)]
pub struct Input {
    text: String,
    cursor: usize,
}

impl Input {
    pub fn new(text: &str, cursor: usize) -> Self {
        Self {
            text: text.to_string(),
            cursor,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn split(&self) -> (&str, &str) {
        self.text.split_at(self.cursor)
    }

    pub fn handle(&mut self, code: KeyCode, control: bool) -> bool {
        match code {
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = self.text.len(),
            KeyCode::Left => self.left(),
            KeyCode::Right => self.right(),
            KeyCode::Backspace => {
                if self.cursor > 0 {
                    self.left();
                    self.text.remove(self.cursor);
                }
            }
            KeyCode::Delete => {
                if self.cursor < self.text.len() {
                    self.text.remove(self.cursor);
                }
            }
            KeyCode::Char('a') if control => self.cursor = 0,
            KeyCode::Char('e') if control => self.cursor = self.text.len(),
            KeyCode::Char('b') if control => self.left(),
            KeyCode::Char('f') if control => self.right(),
            KeyCode::Char('k') if control => self.text.truncate(self.cursor),
            KeyCode::Char('u') if control => {
                self.text.drain(..self.cursor);
                self.cursor = 0;
            }
            KeyCode::Char(c) if !control => {
                self.text.insert(self.cursor, c);
                self.cursor += c.len_utf8();
            }
            _ => return false,
        }
        true
    }

    fn left(&mut self) {
        if let Some(c) = self.text[..self.cursor].chars().next_back() {
            self.cursor -= c.len_utf8();
        }
    }

    fn right(&mut self) {
        if let Some(c) = self.text[self.cursor..].chars().next() {
            self.cursor += c.len_utf8();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_at_the_cursor_with_multibyte_text() {
        let mut input = Input::new("メモ.md", "メモ".len());
        assert_eq!(input.split(), ("メモ", ".md"));
        assert!(input.handle(KeyCode::Char('2'), false));
        assert_eq!(input.text(), "メモ2.md");
        input.handle(KeyCode::Left, false);
        input.handle(KeyCode::Backspace, false);
        assert_eq!(input.split(), ("メ", "2.md"));
        input.handle(KeyCode::Delete, false);
        input.handle(KeyCode::Char('e'), true);
        input.handle(KeyCode::Char('x'), false);
        assert_eq!(input.text(), "メ.mdx");
        input.handle(KeyCode::Char('a'), true);
        input.handle(KeyCode::Backspace, false);
        input.handle(KeyCode::Right, false);
        input.handle(KeyCode::Char('k'), true);
        assert_eq!(input.text(), "メ");
        input.handle(KeyCode::Char('u'), true);
        assert_eq!(input.split(), ("", ""));
        assert!(!input.handle(KeyCode::Tab, false));
    }
}
