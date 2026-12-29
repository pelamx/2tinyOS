//! A text editor with the most used commands of vi: vi [FILE]
#![no_std]
#![no_main]

mod regex;
mod sys;

use core::fmt::Write;
use regex::{Kind, Regex};
use sys::alloc::{format, string::String, vec::Vec};
use sys::fs::Error;
use sys::{Options, Out};

// shortcut: assumes a terminal of at least 80x24, as edit does; ask the terminal for its size when that hurts
const ROWS: usize = 23;
const COLUMNS: usize = 79;
/// How many changes u can take back; each one keeps a copy of the text.
const MAX_UNDO: usize = 50;

const ESCAPE: u8 = 27;
const ENTER: u8 = b'\r';
const PAGE_UP: u8 = 2; // Ctrl-B
const PAGE_DOWN: u8 = 6; // Ctrl-F
// Special keys get numbers that no key we use sends.
const HOME: u8 = 1;
const END: u8 = 5;
const DELETE: u8 = 0x11;
const LEFT: u8 = 0x1c;
const RIGHT: u8 = 0x1d;
const UP: u8 = 0x1e;
const DOWN: u8 = 0x1f;

/// What a motion covers when d, c or y comes before it.
#[derive(Clone, Copy, PartialEq)]
enum Reach {
    Before,
    /// Also the character it ends on.
    Including,
    WholeLines,
}

#[derive(Default)]
struct Vi {
    name: String,
    /// Without the line break at the end of the last line.
    text: Vec<u8>,
    cursor: usize,
    /// Where up and down try to go.
    column: usize,
    /// First visible row.
    top: usize,
    modified: bool,
    message: String,
    /// A key that was read too early.
    waiting: Option<u8>,
    /// What d and y took, and whether it is whole lines.
    taken: Vec<u8>,
    taken_lines: bool,
    undo: Vec<(Vec<u8>, usize)>,
    pattern: String,
    backwards: bool,
}

fn main(args: &str) {
    let options = Options::new(args, "", 0, "vi [ad]   i: yaz, Esc: komut, :w kaydet, :q çık, :q! kaydetmeden çık");
    let mut vi = Vi { name: options.names.into_iter().next().unwrap_or_default(), ..Vi::default() };
    if !vi.name.is_empty() {
        match sys::read(&vi.name) {
            Ok(text) if str::from_utf8(text).is_err() => return eprintln!("bu bir metin dosyası değil"),
            Ok(text) => vi.text = text.strip_suffix(b"\n").unwrap_or(text).into(),
            Err(Error::NotFound) => vi.message = "yeni dosya".into(),
            Err(error) => return sys::complain(&vi.name, error),
        }
    }
    print!("\x1b[?1049h"); // switch to the terminal's second screen
    loop {
        vi.command();
    }
}

fn quit() -> ! {
    print!("\x1b[?1049l");
    sys::exit()
}

impl Vi {
    /// Shows the text and waits for a key.
    fn key(&mut self) -> u8 {
        if let Some(key) = self.waiting.take() {
            return key;
        }
        self.draw();
        let key = sys::read_key().unwrap_or_else(|| quit());
        if key != ESCAPE {
            return if key == b'\n' { ENTER } else { key };
        }
        // Arrows and their neighbours arrive as ESC [ ... letter. No command starts with [.
        self.message.clear();
        self.draw();
        let next = sys::read_key().unwrap_or_else(|| quit());
        if next != b'[' {
            self.waiting = Some(if next == b'\n' { ENTER } else { next });
            return ESCAPE;
        }
        let mut number = 0;
        loop {
            return match sys::read_key().unwrap_or_else(|| quit()) {
                byte @ (b'0'..=b'9' | b';') => {
                    number = byte;
                    continue;
                }
                b'A' => UP,
                b'B' => DOWN,
                b'C' => RIGHT,
                b'D' => LEFT,
                b'H' => HOME,
                b'F' => END,
                b'~' if number == b'3' => DELETE,
                b'~' if number == b'5' => PAGE_UP,
                b'~' if number == b'6' => PAGE_DOWN,
                _ => 0,
            };
        }
    }

    /// Reads a number before a command, and the key after it.
    fn count(&mut self) -> (Option<usize>, u8) {
        let mut count = None;
        loop {
            match self.key() {
                key @ b'0'..=b'9' if key != b'0' || count.is_some() => {
                    let digit = (key - b'0') as usize;
                    count = Some((count.unwrap_or(0) * 10 + digit).min(99_999));
                }
                key => return (count, key),
            }
        }
    }

    fn command(&mut self) {
        let (count, key) = self.count();
        self.message.clear();
        let times = count.unwrap_or(1);
        let (start, end) = (self.line_start(self.cursor), self.line_end(self.cursor));
        match key {
            b'd' | b'c' | b'y' => {
                let (more, motion) = self.count();
                let count = if more.is_some() { more.map(|more| more * times) } else { count };
                if motion == key {
                    let last = self.lines_down(self.cursor, count.unwrap_or(1) - 1);
                    self.apply(key, self.cursor, last, Reach::WholeLines);
                } else {
                    // cw leaves the space after the word.
                    let on_word = self.text.get(self.cursor).is_some_and(|&byte| class(byte) != 0);
                    let motion = if (key, motion) == (b'c', b'w') && on_word { b'e' } else { motion };
                    if let Some((mut to, reach)) = self.motion(motion, count) {
                        // dw on the last word does not touch the next line.
                        if motion == b'w' {
                            to = to.min(end);
                        }
                        self.apply(key, self.cursor, to, reach);
                    }
                }
            }
            b'x' | DELETE => {
                let to = (0..times).fold(self.cursor, |at, _| self.right(at)).min(end);
                self.apply(b'd', self.cursor, to, Reach::Before);
            }
            b'X' => {
                let to = (0..times).fold(self.cursor, |at, _| self.left(at)).max(start);
                self.apply(b'd', self.cursor, to, Reach::Before);
            }
            b's' => self.apply(b'c', self.cursor, self.right(self.cursor).min(end), Reach::Before),
            b'D' => self.apply(b'd', self.cursor, end, Reach::Before),
            b'C' => self.apply(b'c', self.cursor, end, Reach::Before),
            b'S' => self.apply(b'c', start, end, Reach::WholeLines),
            b'Y' => self.apply(b'y', self.cursor, self.lines_down(self.cursor, times - 1), Reach::WholeLines),
            b'i' | b'a' | b'I' | b'A' | b'o' | b'O' => {
                self.remember();
                match key {
                    b'a' => self.cursor = self.right(self.cursor).min(end),
                    b'I' => self.cursor = self.first_letter(start),
                    b'A' => self.cursor = end,
                    b'o' => {
                        self.cursor = end;
                        self.insert(b"\n");
                    }
                    b'O' => {
                        self.cursor = start;
                        self.insert(b"\n");
                        self.cursor = start;
                    }
                    _ => {}
                }
                self.type_text();
            }
            b'p' | b'P' if !self.taken.is_empty() || self.taken_lines => self.put(key == b'p', times),
            b'r' => {
                let new = self.character();
                if self.cursor < end && new[0] >= b' ' {
                    self.remember();
                    self.text.splice(self.cursor..self.right(self.cursor), new);
                }
            }
            b'~' if self.cursor < end => {
                self.remember();
                let byte = &mut self.text[self.cursor];
                *byte = if byte.is_ascii_lowercase() { byte.to_ascii_uppercase() } else { byte.to_ascii_lowercase() };
                self.cursor = self.right(self.cursor);
            }
            b'J' if end < self.text.len() => {
                self.remember();
                let next = self.first_letter(end + 1);
                let has_space = self.text[start..end].last().is_none_or(|&byte| class(byte) == 0);
                let needs_space = !has_space && next < self.line_end(end + 1) && self.text[next] != b')';
                self.text.splice(end..next, needs_space.then_some(b' '));
                self.cursor = end;
            }
            b'u' => match self.undo.pop() {
                Some((text, cursor)) => {
                    (self.text, self.cursor) = (text, cursor);
                    self.modified = true;
                }
                None => self.message = "geri alınacak değişiklik yok".into(),
            },
            b'/' | b'?' => {
                if let Some(pattern) = self.prompt(key as char) {
                    if !pattern.is_empty() {
                        self.pattern = pattern;
                    }
                    self.backwards = key == b'?';
                    if let Some(to) = self.search(self.backwards) {
                        self.cursor = to;
                    }
                }
            }
            b':' => {
                if let Some(line) = self.prompt(':') {
                    self.long_command(line.trim());
                }
            }
            b'Z' if self.key() == b'Z' => self.long_command("x"),
            _ => {
                if let Some((to, _)) = self.motion(key, count) {
                    self.cursor = to;
                }
            }
        }
        // Outside of typing, the cursor is on a character, not after the last one.
        self.cursor = self.cursor.min(self.text.len());
        if self.cursor == self.line_end(self.cursor) && self.cursor > self.line_start(self.cursor) {
            self.cursor = self.left(self.cursor);
        }
        let is_vertical = matches!(key, b'j' | b'k' | UP | DOWN | PAGE_UP | PAGE_DOWN);
        if matches!(key, b'$' | END) {
            self.column = usize::MAX;
        } else if !is_vertical {
            self.column = characters(&self.text[self.line_start(self.cursor)..self.cursor]);
        }
    }

    /// Where a motion leads; None if there is no such place or motion.
    fn motion(&mut self, key: u8, count: Option<usize>) -> Option<(usize, Reach)> {
        let times = count.unwrap_or(1);
        let at = self.cursor;
        let (start, end) = (self.line_start(at), self.line_end(at));
        let repeat = |step: &dyn Fn(usize) -> usize| (0..times).fold(at, |at, _| step(at));
        Some(match key {
            b'h' | LEFT | 0x08 | 0x7f => (repeat(&|at| self.left(at)).max(start), Reach::Before),
            b'l' | RIGHT | b' ' => (repeat(&|at| self.right(at)).min(end), Reach::Before),
            b'j' | DOWN | ENTER | PAGE_DOWN => {
                let lines = if key == PAGE_DOWN { times * (ROWS - 2) } else { times };
                let line = self.line_start(self.lines_down(at, lines));
                (self.at_column(line), Reach::WholeLines)
            }
            b'k' | UP | PAGE_UP => {
                let lines = if key == PAGE_UP { times * (ROWS - 2) } else { times };
                let line = (0..lines).fold(start, |line, _| self.line_start(line.saturating_sub(1)));
                (self.at_column(line), Reach::WholeLines)
            }
            b'0' | HOME => (start, Reach::Before),
            b'^' => (self.first_letter(start), Reach::Before),
            b'$' | END => (self.line_end(self.lines_down(at, times - 1)), Reach::Before),
            b'w' => (repeat(&|at| self.next_word(at)), Reach::Before),
            b'b' => (repeat(&|at| self.previous_word(at)), Reach::Before),
            b'e' => (repeat(&|at| self.word_end(at)), Reach::Including),
            b'G' => {
                let line = count.map_or(usize::MAX, |count| count.max(1) - 1);
                (self.first_letter(self.line_start(self.lines_down(0, line))), Reach::WholeLines)
            }
            b'g' if self.key() == b'g' => {
                (self.first_letter(self.line_start(self.lines_down(0, times - 1))), Reach::WholeLines)
            }
            b'f' | b't' => {
                let wanted = self.character();
                let line = &self.text[..end];
                let mut found = at;
                for _ in 0..times {
                    let from = self.right(found);
                    found = from + line.get(from..)?.windows(wanted.len()).position(|part| part == wanted)?;
                }
                (if key == b't' { self.left(found) } else { found }, Reach::Including)
            }
            b'n' => (self.search(self.backwards)?, Reach::Before),
            b'N' => (self.search(!self.backwards)?, Reach::Before),
            _ => return None,
        })
    }

    /// Deletes, changes or copies the part between two places.
    fn apply(&mut self, command: u8, a: usize, b: usize, reach: Reach) {
        let (mut start, mut end) = (a.min(b), a.max(b));
        match reach {
            Reach::Before => {}
            Reach::Including => end = self.right(end),
            Reach::WholeLines => (start, end) = (self.line_start(start), self.line_end(end)),
        }
        let is_lines = reach == Reach::WholeLines;
        if start == end && !is_lines && command != b'c' {
            return;
        }
        self.taken = self.text[start..end].into();
        self.taken_lines = is_lines;
        if command != b'y' {
            self.remember();
            // The line break after the lines goes too, or the one before them at the end of the text.
            if is_lines && command == b'd' {
                if end < self.text.len() {
                    end += 1;
                } else {
                    start = start.saturating_sub(1);
                }
            }
            self.text.drain(start..end);
        }
        self.cursor = start;
        if command == b'c' {
            self.type_text();
        } else if is_lines && command == b'd' {
            self.cursor = self.first_letter(self.line_start(start));
        }
    }

    fn put(&mut self, after: bool, times: usize) {
        self.remember();
        let (start, end) = (self.line_start(self.cursor), self.line_end(self.cursor));
        let text = self.taken.clone();
        if !self.taken_lines {
            if after {
                self.cursor = self.right(self.cursor).min(end);
            }
            (0..times).for_each(|_| self.insert(&text));
            self.cursor = self.left(self.cursor);
            return;
        }
        self.cursor = if after { end } else { start };
        for _ in 0..times {
            if after {
                self.insert(b"\n");
            }
            self.insert(&text);
            if !after {
                self.insert(b"\n");
            }
        }
        self.cursor = self.first_letter(if after { end + 1 } else { start });
    }

    /// Takes text until Esc.
    fn type_text(&mut self) {
        self.modified = true;
        loop {
            self.message = "-- YAZMA --   Esc: komutlara dön".into();
            let (start, end) = (self.line_start(self.cursor), self.line_end(self.cursor));
            match self.key() {
                ESCAPE => {
                    self.message.clear();
                    self.cursor = self.left(self.cursor).max(start);
                    return;
                }
                ENTER => self.insert(b"\n"),
                0x08 | 0x7f => {
                    let from = self.left(self.cursor);
                    self.text.drain(from..self.cursor);
                    self.cursor = from;
                }
                DELETE => {
                    self.text.drain(self.cursor..self.right(self.cursor));
                }
                HOME => self.cursor = start,
                END => self.cursor = end,
                key @ (LEFT | RIGHT | UP | DOWN | PAGE_UP | PAGE_DOWN) => {
                    self.column = characters(&self.text[start..self.cursor]);
                    if let Some((to, _)) = self.motion(key, None) {
                        self.cursor = to;
                    }
                }
                key if key >= b' ' || key == b'\t' => self.insert(&[key]),
                _ => {}
            }
        }
    }

    /// Reads one character of any length.
    fn character(&mut self) -> Vec<u8> {
        let first = self.key();
        let mut bytes = Vec::from([first]);
        // The bytes of one character come together.
        (1..first.leading_ones()).for_each(|_| bytes.extend(sys::read_key()));
        bytes
    }

    /// Reads a line at the bottom of the screen; None after Esc.
    fn prompt(&mut self, start: char) -> Option<String> {
        let mut line = Vec::new();
        loop {
            self.message = format!("{start}{}", String::from_utf8_lossy(&line));
            match self.key() {
                ENTER => {
                    self.message.clear();
                    return String::from_utf8(line).ok();
                }
                ESCAPE => {
                    self.message.clear();
                    return None;
                }
                0x08 | 0x7f => {
                    while line.pop().is_some_and(is_continuation) {}
                }
                key if key >= b' ' => line.push(key),
                _ => {}
            }
        }
    }

    fn long_command(&mut self, line: &str) {
        let (command, name) = line.split_once(' ').unwrap_or((line, ""));
        match command {
            "" => {}
            "w" | "w!" => {
                self.save(name.trim());
            }
            "wq" | "wq!" | "x" => {
                if self.save(name.trim()) {
                    quit();
                }
            }
            "q" if self.modified => self.message = "KAYDEDİLMEDİ! :w kaydeder, :q! kaydetmeden çıkar".into(),
            "q" | "q!" => quit(),
            "$" => self.cursor = self.line_start(self.text.len()),
            _ => match command.parse::<usize>() {
                Ok(line) => self.cursor = self.line_start(self.lines_down(0, line.max(1) - 1)),
                Err(_) => self.message = format!("bilinmeyen komut: {line}"),
            },
        }
    }

    fn save(&mut self, name: &str) -> bool {
        // As in vi, a file that is not the open one stays safe.
        if !name.is_empty() && name != self.name && sys::exists(name) {
            self.message = format!("{name}: zaten var");
            return false;
        }
        let name = String::from(if name.is_empty() { &self.name } else { name });
        if name.is_empty() {
            self.message = "dosyanın adı yok: :w <ad>".into();
            return false;
        }
        let mut text = self.text.clone();
        if !text.is_empty() {
            text.push(b'\n');
        }
        match sys::write_file(&name, &text) {
            Ok(()) => {
                self.message = format!("{name} kaydedildi, {} bayt", text.len());
                if self.name.is_empty() {
                    self.name = name.clone();
                }
                if self.name == name {
                    self.modified = false;
                }
                true
            }
            Err(error) => {
                self.message = format!("{name}: {}", error.text());
                false
            }
        }
    }

    /// The next place where the pattern matches; goes on at the other end of the text.
    fn search(&mut self, backwards: bool) -> Option<usize> {
        let Some(mut regex) = Regex::new(&self.pattern, Kind::Basic, false).filter(|_| !self.pattern.is_empty()) else {
            self.message = "desen hatalı".into();
            return None;
        };
        let mut places = Vec::new();
        let mut start = 0;
        for line in self.text.split(|&byte| byte == b'\n') {
            let mut from = 0;
            while let Some(found) = regex.find(line, from) {
                places.push(start + found[0]);
                from = found[1].max(found[0] + 1);
                if from > line.len() {
                    break;
                }
            }
            start += line.len() + 1;
        }
        let next = if backwards {
            places.iter().rev().find(|&&place| place < self.cursor).or(places.last())
        } else {
            places.iter().find(|&&place| place > self.cursor).or(places.first())
        };
        if next.is_none() {
            self.message = format!("bulunamadı: {}", self.pattern);
        }
        next.copied()
    }

    /// Keeps the text for u. Every change starts with this.
    fn remember(&mut self) {
        if self.undo.len() == MAX_UNDO {
            self.undo.remove(0);
        }
        self.undo.push((self.text.clone(), self.cursor));
        self.modified = true;
    }

    fn insert(&mut self, text: &[u8]) {
        self.text.splice(self.cursor..self.cursor, text.iter().copied());
        self.cursor += text.len();
    }

    fn left(&self, at: usize) -> usize {
        (0..at).rev().find(|&i| !is_continuation(self.text[i])).unwrap_or(0)
    }

    fn right(&self, at: usize) -> usize {
        (at + 1..self.text.len()).find(|&i| !is_continuation(self.text[i])).unwrap_or(self.text.len())
    }

    fn line_start(&self, at: usize) -> usize {
        self.text[..at].iter().rposition(|&byte| byte == b'\n').map_or(0, |i| i + 1)
    }

    fn line_end(&self, at: usize) -> usize {
        self.text[at..].iter().position(|&byte| byte == b'\n').map_or(self.text.len(), |i| at + i)
    }

    /// The end of the line some lines further down, or of the last line.
    fn lines_down(&self, at: usize, lines: usize) -> usize {
        let mut end = self.line_end(at);
        for _ in 0..lines {
            if end == self.text.len() {
                break;
            }
            end = self.line_end(end + 1);
        }
        end
    }

    fn first_letter(&self, start: usize) -> usize {
        let line = &self.text[start..self.line_end(start)];
        start + line.iter().position(|&byte| class(byte) != 0).unwrap_or(line.len())
    }

    /// The wanted column in the line that starts here, or the line's end.
    fn at_column(&self, start: usize) -> usize {
        start + skip(&self.text[start..self.line_end(start)], self.column)
    }

    fn class_at(&self, at: usize) -> u8 {
        self.text.get(at).map_or(0, |&byte| class(byte))
    }

    fn next_word(&self, mut at: usize) -> usize {
        let old = self.class_at(at);
        while at < self.text.len() && old != 0 && self.class_at(at) == old {
            at += 1;
        }
        while at < self.text.len() && self.class_at(at) == 0 {
            at += 1;
        }
        at
    }

    fn previous_word(&self, mut at: usize) -> usize {
        while at > 0 && self.class_at(at - 1) == 0 {
            at -= 1;
        }
        let word = self.class_at(at.saturating_sub(1));
        while at > 0 && self.class_at(at - 1) == word {
            at -= 1;
        }
        at
    }

    /// The last character of this word, or of the next one if the cursor is there already.
    fn word_end(&self, at: usize) -> usize {
        let mut end = self.right(at);
        while end < self.text.len() && self.class_at(end) == 0 {
            end += 1;
        }
        let word = self.class_at(end);
        while end < self.text.len() && self.class_at(end) == word {
            end += 1;
        }
        self.left(end)
    }

    fn draw(&mut self) {
        let start = self.line_start(self.cursor);
        let row = self.text[..start].iter().filter(|&&byte| byte == b'\n').count();
        let column = characters(&self.text[start..self.cursor]);
        self.top = self.top.clamp((row + 1).saturating_sub(ROWS), row);
        let left = (column + 1).saturating_sub(COLUMNS);

        let mut out = Out::default();
        out.put(b"\x1b[H");
        let mut lines = self.text.split(|&byte| byte == b'\n').skip(self.top);
        for _ in 0..ROWS {
            match lines.next() {
                Some(line) => {
                    let line = &line[skip(line, left)..];
                    // Control characters in the file must not reach the terminal.
                    // shortcut: a tab takes one column; widen it when files with tabs look too wrong
                    for &byte in &line[..skip(line, COLUMNS)] {
                        out.put(&[if byte == b'\t' { b' ' } else if byte.is_ascii_control() { b'?' } else { byte }]);
                    }
                }
                None => out.put(b"~"),
            }
            out.put(b"\x1b[K\n");
        }
        let star = if self.modified { "*" } else { "" };
        let place = format!("{}{star}  {}:{}", self.name, row + 1, column + 1);
        let status = if self.message.is_empty() { &place } else { &self.message };
        let status = &status[..skip(status.as_bytes(), COLUMNS)];
        let _ = write!(out, "\x1b[7m{status}\x1b[m\x1b[K\x1b[{};{}H", row - self.top + 1, column - left + 1);
    }
}

/// 0 for space, 1 for letters and digits, 2 for other signs. A word has one class.
fn class(byte: u8) -> u8 {
    match byte {
        b' ' | b'\t' | b'\n' => 0,
        b'_' | 0x80.. => 1,
        _ if byte.is_ascii_alphanumeric() => 1,
        _ => 2,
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
