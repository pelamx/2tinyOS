//! Shows files page by page: less [-N] FILE... Space and b turn pages, arrows move by a line, g and G jump to the
//! ends, / searches, n repeats the search, q quits.
#![no_std]
#![no_main]

mod regex;
mod sys;

use regex::{Kind, Regex};
use sys::Options;
use sys::alloc::string::String;
use sys::alloc::vec::Vec;

// shortcut: assumes 80x24 and cuts longer lines off, like edit
const ROWS: usize = 23;
const COLUMNS: usize = 79;

fn main(args: &str) {
    let options = Options::new(args, "<N", 1, "less [-N satır no] <ad>...");
    let lines: Vec<&[u8]> = options.files().flat_map(|(_, data)| sys::lines(data)).collect();
    if lines.is_empty() {
        return;
    }
    let last = lines.len().saturating_sub(ROWS);
    let mut top = 0;
    let mut message = "q: çık, /: ara";
    let mut search: Option<Regex> = None;
    print!("\x1b[?1049h"); // switch to the terminal's second screen
    loop {
        let mut page = String::from("\x1b[H");
        for row in top..top + ROWS {
            let line = lines.get(row).copied().unwrap_or(b"~");
            let number = if options.has('N') && row < lines.len() { sys::alloc::format!("{:6} ", row + 1) } else { String::new() };
            page.push_str(&number);
            let letters = line.utf8_chunks().flat_map(|chunk| chunk.valid().chars());
            // Control characters could take over the terminal.
            page.extend(letters.take(COLUMNS - number.len()).map(|c| if c.is_control() { ' ' } else { c }));
            page.push_str("\x1b[K\r\n");
        }
        let _ = sys::write(page.as_bytes());
        print!("\x1b[7m{}/{} ({message})\x1b[m\x1b[K", (top + ROWS).min(lines.len()), lines.len());
        message = "q: çık, /: ara";
        let key = key();
        top = match key {
            None | Some(b'q') => break,
            Some(b' ') => top + ROWS,
            Some(b'b') => top.saturating_sub(ROWS),
            Some(b'j' | b'\r' | b'\n') => top + 1,
            Some(b'k') => top.saturating_sub(1),
            Some(b'g') => 0,
            Some(b'G') => last,
            Some(b'/' | b'n') => {
                if key == Some(b'/') {
                    search = read_pattern().and_then(|pattern| Regex::new(&pattern, Kind::Basic, false));
                }
                let found = search.as_mut().and_then(|search| {
                    (top + 1..lines.len()).chain(0..=top).find(|&row| search.find(lines[row], 0).is_some())
                });
                if found.is_none() {
                    message = "bulunamadı";
                }
                found.unwrap_or(top)
            }
            _ => top,
        }
        .min(last);
    }
    print!("\x1b[?1049l");
}

/// Reads what to search for in the last row; Enter ends it.
fn read_pattern() -> Option<String> {
    let mut bytes = Vec::new();
    loop {
        print!("\r/{}\x1b[K", String::from_utf8_lossy(&bytes));
        match sys::read_key()? {
            b'\r' | b'\n' => return String::from_utf8(bytes).ok().filter(|pattern| !pattern.is_empty()),
            0x08 | 0x7f => {
                // A letter may take several bytes.
                while bytes.pop().is_some_and(|byte| byte & 0xc0 == 0x80) {}
            }
            byte if byte >= b' ' => bytes.push(byte),
            _ => return None,
        }
    }
}

/// Reads a key and turns arrows and page keys, which arrive as ESC [ ..., into the letters for them.
fn key() -> Option<u8> {
    let key = sys::read_key()?;
    if key != 27 {
        return Some(key);
    }
    sys::read_key()?;
    let code = sys::read_key()?;
    if code.is_ascii_digit() {
        sys::read_key()?;
    }
    Some(match code {
        b'A' => b'k',
        b'B' => b'j',
        b'5' => b'b',
        b'6' => b' ',
        _ => 0,
    })
}
