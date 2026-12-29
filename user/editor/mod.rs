//! Reads lines from the keyboard: arrow keys move in the line and bring back earlier ones, Tab completes names.

use crate::BUILTINS;
use crate::sys::alloc::{collections::VecDeque, format, string::String, vec::Vec};
use crate::sys;

pub const CTRL_C: u8 = 3;
/// How many lines the arrow keys can bring back.
const MAX_HISTORY: usize = 500;

// What the arrow keys and their neighbours become. In many shells Ctrl and a letter gives the same.
const HOME: u8 = 1;
const LEFT: u8 = 2;
const DELETE: u8 = 4;
const END: u8 = 5;
const RIGHT: u8 = 6;
const DOWN: u8 = 14;
const UP: u8 = 16;

fn get_byte() -> u8 {
    // Without a keyboard there is nothing more to do.
    sys::read_key().unwrap_or_else(|| sys::exit())
}

fn get_key() -> u8 {
    let byte = get_byte();
    // Special keys arrive as ESC, [ or O, perhaps a number, and a last character.
    if byte != 0x1b {
        return byte;
    }
    if !matches!(get_byte(), b'[' | b'O') {
        return 0;
    }
    let mut number = 0;
    loop {
        return match get_byte() {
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
            _ => 0,
        };
    }
}

fn show(text: &[u8]) {
    let _ = sys::write(text);
}

fn is_middle(byte: u8) -> bool {
    byte & 0xc0 == 0x80
}

/// Moves the cursor back over this text. Turkish letters take several bytes but one place.
// shortcut: stops at the left edge, so a line longer than the screen looks wrong while it is changed
fn go_back(text: &[u8]) {
    show(&text.iter().filter(|byte| !is_middle(**byte)).map(|_| 8).collect::<Vec<u8>>());
}

#[derive(Default)]
pub struct Editor {
    /// The newest line is the last one.
    history: VecDeque<Vec<u8>>,
}

impl Editor {
    /// None after Ctrl-C.
    pub fn read_line(&mut self, prompt: &str) -> Option<String> {
        show(prompt.as_bytes());
        let mut line: Vec<u8> = Vec::new();
        let (mut cursor, mut age) = (0, 0);
        loop {
            let key = get_key();
            let before = (0..cursor).rev().find(|&i| !is_middle(line[i])).unwrap_or(0);
            let after = (cursor + 1..line.len()).find(|&i| !is_middle(line[i])).unwrap_or(line.len());
            match key {
                b'\r' | b'\n' => {
                    show(b"\n");
                    if !line.trim_ascii().is_empty() && self.history.back() != Some(&line) {
                        self.history.push_back(line.clone());
                        if self.history.len() > MAX_HISTORY {
                            self.history.pop_front();
                        }
                    }
                    return Some(String::from_utf8_lossy(&line).into());
                }
                CTRL_C => {
                    show(b"^C\n");
                    return None;
                }
                UP | DOWN => {
                    let new = if key == UP { age + 1 } else { usize::max(age, 1) - 1 };
                    if new > self.history.len() {
                        continue;
                    }
                    go_back(&line[..cursor]);
                    // Age 0 is the empty line after the newest one.
                    line = if new == 0 { Vec::new() } else { self.history[self.history.len() - new].clone() };
                    (cursor, age) = (line.len(), new);
                    show(&line);
                    show(b"\x1b[J");
                }
                LEFT => {
                    go_back(&line[before..cursor]);
                    cursor = before;
                }
                RIGHT => {
                    show(&line[cursor..after]);
                    cursor = after;
                }
                HOME => {
                    go_back(&line[..cursor]);
                    cursor = 0;
                }
                END => {
                    show(&line[cursor..]);
                    cursor = line.len();
                }
                0x08 | 0x7f | DELETE => {
                    let (start, end) = if key == DELETE { (cursor, after) } else { (before, cursor) };
                    go_back(&line[start..cursor]);
                    line.drain(start..end);
                    cursor = start;
                    show(&line[cursor..]);
                    show(b"\x1b[J");
                    go_back(&line[cursor..]);
                }
                b'\t' => {
                    let new = complete(&line[..cursor], || {
                        show(prompt.as_bytes());
                        show(&line);
                        go_back(&line[cursor..]);
                    });
                    insert(&mut line, &mut cursor, &new);
                }
                _ if key >= b' ' => {
                    // The bytes of one character come together.
                    let mut character = Vec::from([key]);
                    character.extend((1..key.leading_ones()).map(|_| get_byte()));
                    insert(&mut line, &mut cursor, &character);
                }
                _ => {}
            }
        }
    }
}

fn insert(line: &mut Vec<u8>, cursor: &mut usize, text: &[u8]) {
    line.splice(*cursor..*cursor, text.iter().copied());
    show(&line[*cursor..]);
    *cursor += text.len();
    go_back(&line[*cursor..]);
}

/// What Tab adds. If there are several ways to go on, it lists them and calls `redraw`.
fn complete(line: &[u8], redraw: impl Fn()) -> Vec<u8> {
    let start = line.iter().rposition(|byte| b" |;&<>(".contains(byte)).map_or(0, |i| i + 1);
    let Ok(word) = str::from_utf8(&line[start..]) else { return Vec::new() };
    let is_command = matches!(line[..start].trim_ascii_end().last(), None | Some(b'|' | b';' | b'&' | b'('));
    let (folder, last) = word.rsplit_once('/').map_or(("", word), |(folder, _)| word.split_at(folder.len() + 1));
    let list = |folder: &str| sys::list(folder).unwrap_or_default().into_iter().map(|entry| entry.name);
    let mut names: Vec<String> = list(if folder.is_empty() { "." } else { folder }).collect();
    if is_command && folder.is_empty() {
        names.extend(list("/bin"));
        names.extend(BUILTINS.map(String::from));
    }
    // The lists also have what is in the folders below.
    names.retain(|name| name.starts_with(last) && !name.trim_end_matches('/').contains('/'));
    names.retain(|name| !name.starts_with('.') || last.starts_with('.'));
    names.sort();
    names.dedup();
    let Some(first) = names.first() else { return Vec::new() };
    let mut common = first.as_str();
    while !names.iter().all(|name| name.starts_with(common)) {
        common = &common[..common.char_indices().next_back().map_or(0, |(i, _)| i)];
    }
    let new = common[last.len()..].replace(' ', "\\ ");
    if names.len() == 1 && !first.ends_with('/') {
        return format!("{new} ").into_bytes();
    }
    if names.len() > 1 && new.is_empty() {
        show(format!("\n{}\n", names.join("  ")).as_bytes());
        redraw();
    }
    new.into_bytes()
}
