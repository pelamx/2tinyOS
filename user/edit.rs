//! A small full-screen text editor: edit FILE
#![no_std]
#![no_main]

mod sys;

use sys::fs::{Error, MAX_SIZE};

// shortcut: assumes a terminal of at least 80x24; ask the terminal for its size when that hurts
const ROWS: usize = 23;
const COLUMNS: usize = 79;

const CTRL_Q: u8 = 17;
const CTRL_S: u8 = 19;
const ESCAPE: u8 = 27;

static mut TEXT: [u8; MAX_SIZE] = [0; MAX_SIZE];

struct Editor {
    text: &'static mut [u8; MAX_SIZE],
    len: usize,
    cursor: usize,
    /// First visible row.
    top: usize,
    modified: bool,
    message: &'static str,
}

fn main(name: &str) {
    if name.is_empty() {
        println!("kullanım: edit <dosya>");
        return;
    }
    // SAFETY: main runs once, and nothing else refers to TEXT.
    let text = unsafe { &mut *&raw mut TEXT };
    let len = match sys::read_file(name, text) {
        Ok(len) => len,
        Err(Error::NotFound) => 0,
        Err(error) => {
            println!("{}", error.text());
            return;
        }
    };
    if str::from_utf8(&text[..len]).is_err() {
        println!("bu bir metin dosyası değil");
        return;
    }
    let mut editor = Editor { text, len, cursor: 0, top: 0, modified: false, message: "" };
    print!("\x1b[?1049h"); // switch to the terminal's second screen
    editor.run(name);
    print!("\x1b[?1049l");
}

impl Editor {
    fn run(&mut self, name: &str) {
        let mut quitting = false;
        loop {
            self.draw(name);
            let Some(key) = sys::read_key() else { return };
            self.message = "";
            if key == CTRL_Q {
                if quitting || !self.modified {
                    return;
                }
                quitting = true;
                self.message = "KAYDEDİLMEDİ! Yine de çıkmak için tekrar Ctrl-Q";
                continue;
            }
            quitting = false;
            match key {
                CTRL_S => {
                    self.message = match sys::write_file(name, &self.text[..self.len]) {
                        Ok(()) => {
                            self.modified = false;
                            "kaydedildi"
                        }
                        Err(error) => error.text(),
                    }
                }
                ESCAPE => self.escape_sequence(),
                b'\r' | b'\n' => self.insert(b'\n'),
                b'\t' => (0..4).for_each(|_| self.insert(b' ')),
                0x08 | 0x7f if self.cursor > 0 => {
                    self.cursor = self.left();
                    self.delete();
                }
                b' '..0x7f | 0x80.. => self.insert(key),
                _ => {}
            }
        }
    }

    /// Handles arrows, Home, End and Delete, which arrive as ESC [ ... letter.
    fn escape_sequence(&mut self) {
        sys::read_key();
        let mut parameter = 0;
        let last = loop {
            match sys::read_key() {
                Some(byte @ b'0'..=b'9' | byte @ b';') => parameter = byte,
                other => break other,
            }
        };
        let start = self.line_start(self.cursor);
        let end = self.line_end(self.cursor);
        match last {
            Some(b'A') if start > 0 => self.cursor = self.at_column(self.line_start(start - 1), self.column()),
            Some(b'B') if end < self.len => self.cursor = self.at_column(end + 1, self.column()),
            Some(b'C') => self.cursor = self.right(),
            Some(b'D') => self.cursor = self.left(),
            Some(b'H') => self.cursor = start,
            Some(b'F') => self.cursor = end,
            Some(b'~') if parameter == b'3' => self.delete(),
            _ => {}
        }
    }

    fn insert(&mut self, byte: u8) {
        // Stop 4 bytes early, so a character of several bytes is never cut in half.
        if self.len + 4 > MAX_SIZE && !is_continuation(byte) {
            self.message = "dosya doldu (en fazla 64 KB)";
            return;
        }
        self.text.copy_within(self.cursor..self.len, self.cursor + 1);
        self.text[self.cursor] = byte;
        self.len += 1;
        self.cursor += 1;
        self.modified = true;
    }

    /// Deletes the character at the cursor.
    fn delete(&mut self) {
        let end = self.right();
        if end > self.cursor {
            self.text.copy_within(end..self.len, self.cursor);
            self.len -= end - self.cursor;
            self.modified = true;
        }
    }

    fn left(&self) -> usize {
        (0..self.cursor).rev().find(|&i| !is_continuation(self.text[i])).unwrap_or(0)
    }

    fn right(&self) -> usize {
        (self.cursor + 1..self.len).find(|&i| !is_continuation(self.text[i])).unwrap_or(self.len)
    }

    fn line_start(&self, position: usize) -> usize {
        self.text[..position].iter().rposition(|&byte| byte == b'\n').map_or(0, |i| i + 1)
    }

    fn line_end(&self, position: usize) -> usize {
        self.text[position..self.len].iter().position(|&byte| byte == b'\n').map_or(self.len, |i| position + i)
    }

    /// The cursor's column, counted in characters.
    fn column(&self) -> usize {
        characters(&self.text[self.line_start(self.cursor)..self.cursor])
    }

    /// The position of a column in the line that starts at `start`, or the line's end if it is shorter.
    fn at_column(&self, start: usize, column: usize) -> usize {
        let line = &self.text[start..self.line_end(start)];
        start + skip(line, column)
    }

    fn draw(&mut self, name: &str) {
        let row = self.text[..self.cursor].iter().filter(|&&byte| byte == b'\n').count();
        let column = self.column();
        self.top = self.top.clamp((row + 1).saturating_sub(ROWS), row);
        let left = (column + 1).saturating_sub(COLUMNS);

        print!("\x1b[H");
        let mut lines = self.text[..self.len].split(|&byte| byte == b'\n').skip(self.top);
        for _ in 0..ROWS {
            match lines.next() {
                Some(line) => {
                    let line = &line[skip(line, left)..];
                    let line = &line[..skip(line, COLUMNS)];
                    // Control characters in the file must not reach the terminal.
                    for (i, part) in line.split(|byte| byte.is_ascii_control()).enumerate() {
                        if i > 0 {
                            print!("?");
                        }
                        let _ = sys::write(part);
                    }
                }
                None => print!("~"),
            }
            print!("\x1b[K\n");
        }
        let star = if self.modified { "*" } else { "" };
        let help = if self.message.is_empty() { "Ctrl-S kaydet, Ctrl-Q çık" } else { self.message };
        print!("\x1b[7m{name}{star}  {help}\x1b[m\x1b[K");
        print!("\x1b[{};{}H", row - self.top + 1, column - left + 1);
    }
}

fn is_continuation(byte: u8) -> bool {
    byte & 0xc0 == 0x80
}

fn characters(bytes: &[u8]) -> usize {
    bytes.iter().filter(|&&byte| !is_continuation(byte)).count()
}

/// How many bytes the first `count` characters take.
fn skip(line: &[u8], count: usize) -> usize {
    let mut starts = (0..line.len()).filter(|&i| !is_continuation(line[i]));
    starts.nth(count).unwrap_or(line.len())
}
