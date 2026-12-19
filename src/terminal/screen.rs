use portable_pty::PtySize;
use std::collections::VecDeque;
use vt100::capture::{RowContents, basic_formatted_to_plain};

const HISTORY: usize = 1000;
#[derive(Default)]
struct History(VecDeque<String>);
impl vt100::Callbacks for History {
    fn on_scroll(&mut self, row: RowContents<'_>, alternate: bool) {
        if alternate {
            return;
        }
        let mut plain = String::new();
        let _ = row.write_formatted_basic(&mut plain, &mut Default::default());
        if self.0.len() == HISTORY {
            self.0.pop_front();
        }
        self.0.push_back(basic_formatted_to_plain(&plain).collect());
    }
}

// Only retain printable cells. The parser has no OSC clipboard, window,
// network or stdin callbacks; it cannot answer a process or select a URL.
pub(super) struct Display {
    parser: vt100::Parser<History>,
    dirty: bool,
}
impl Display {
    pub fn new(size: PtySize) -> Self {
        Self {
            parser: vt100::Parser::new_with_callbacks(
                size.rows.try_into().unwrap(),
                size.cols.try_into().unwrap(),
                0,
                History::default(),
            ),
            dirty: true,
        }
    }
    pub fn resize(&mut self, size: PtySize) {
        self.parser
            .set_size(size.rows.try_into().unwrap(), size.cols.try_into().unwrap());
        self.dirty = true;
    }
    pub fn feed(&mut self, bytes: &[u8]) {
        self.parser.process(bytes);
        self.dirty = true;
    }
    pub fn refresh(&mut self, output: &mut Vec<String>) {
        if !std::mem::take(&mut self.dirty) {
            return;
        }
        output.clear();
        let screen = self.parser.screen();
        if !screen.alternate_screen() {
            output.extend(self.parser.callbacks().0.iter().cloned());
        }
        let height = screen.cursor_position().0 as usize + 1;
        let min = output.len() + height;
        output.extend(screen.rows(0, screen.size().1.get()));
        while output.len() > min && output.last().is_some_and(String::is_empty) {
            output.pop();
        }
    }
}
#[cfg(test)]
impl Display {
    pub(super) fn dimensions(&self) -> (u16, u16) {
        let (r, c) = self.parser.screen().size();
        (r.get(), c.get())
    }
}
