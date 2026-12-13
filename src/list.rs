#[derive(Default)]
pub struct ListView {
    pub cursor: usize,
    pub offset: usize,
}

impl ListView {
    fn max_offset(len: usize, height: usize) -> usize {
        len.saturating_sub(height.max(1))
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn clamp(&mut self, len: usize, height: usize) {
        self.cursor = self.cursor.min(len.saturating_sub(1));
        self.offset = self.offset.min(Self::max_offset(len, height));
    }

    pub fn move_to(&mut self, index: usize, len: usize, height: usize) {
        self.cursor = index.min(len.saturating_sub(1));
        if self.cursor < self.offset {
            self.offset = self.cursor;
        } else if height > 0 && self.cursor >= self.offset + height {
            self.offset = self.cursor + 1 - height;
        }
    }

    pub fn move_by(&mut self, delta: isize, len: usize, height: usize) {
        self.move_to(self.cursor.saturating_add_signed(delta), len, height);
    }

    pub fn center(&mut self, index: usize, len: usize, height: usize) {
        self.cursor = index.min(len.saturating_sub(1));
        self.offset = self
            .cursor
            .saturating_sub(height / 2)
            .min(Self::max_offset(len, height));
    }

    pub fn scroll(&mut self, delta: isize, len: usize, height: usize) {
        self.offset = self
            .offset
            .saturating_add_signed(delta)
            .min(Self::max_offset(len, height));
    }

    pub fn index_at(&self, line: usize, len: usize, height: usize) -> Option<usize> {
        let index = self.offset + line;
        (line < height && index < len).then_some(index)
    }
}
