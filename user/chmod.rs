//! Changes who may do what with files: chmod [-R] MODE FILE...
#![no_std]
#![no_main]

mod sys;

use sys::Options;
use sys::fs::{AS_OWNER, ENTER, READ, WRITE};

const USAGE: &str = "chmod [-R klasörün içindekiler de] <izinler> <ad>...
  izinler: +x çalıştırılabilir, o-rwx başkalarına kapalı, u+w sahibi yazabilir, 600 yalnızca sahibi okur ve yazar
  u sahibi, o başkaları, a herkes; r okuma, w yazma, x çalıştırma; grup yok";

fn main(args: &str) {
    // -x and the like are modes, not options.
    let words = sys::words(args);
    let is_mode = |word: &&sys::alloc::string::String| word.starts_with('-') && word.trim_start_matches(['-', 'r', 'w', 'x', 's']).is_empty() && word.len() > 1;
    let minus = words.iter().find(is_mode).cloned();
    let rest: sys::alloc::vec::Vec<_> = words.into_iter().filter(|word| Some(word) != minus.as_ref()).collect();
    let mut options = Options::new(&rest.join("\0"), "R", 1, USAGE);
    let mode = minus.unwrap_or_else(|| options.names.remove(0));
    if options.names.is_empty() || change(0, &mode).is_none() {
        options.fail();
    }
    for path in sys::with_inside(&options.names, options.has('R')) {
        let Some(entry) = sys::entry(&path) else {
            sys::complain(&path, sys::fs::Error::NotFound);
            continue;
        };
        if let Err(error) = sys::set_rights(&path, None, change(entry.rights.mode, &mode)) {
            sys::complain(&path, error);
        }
    }
}

/// The new mode; None if the text is not one.
fn change(old: u32, text: &str) -> Option<u32> {
    if text.bytes().all(|byte| byte.is_ascii_digit()) {
        return u32::from_str_radix(text, 8).ok().filter(|&mode| mode <= 0o7777);
    }
    let mut mode = old;
    for part in text.split(',') {
        let at = part.find(['+', '-', '='])?;
        let (who, sign, letters) = (&part[..at], part.as_bytes()[at], &part[at + 1..]);
        let mut places = 0;
        for c in who.chars() {
            places |= match c {
                'u' => 0o100,
                'g' => 0o010,
                'o' => 0o001,
                'a' => 0o111,
                _ => return None,
            };
        }
        // Without a letter it is for everybody, but only the owner may write.
        let is_open = who.is_empty();
        if is_open {
            places = 0o111;
        }
        let mut bits = 0;
        for c in letters.chars() {
            bits |= match c {
                'r' => places * READ,
                'w' if is_open && sign != b'-' => 0o100 * WRITE,
                'w' => places * WRITE,
                'x' => places * ENTER,
                's' => AS_OWNER,
                _ => return None,
            };
        }
        mode = match sign {
            b'+' => mode | bits,
            b'-' => mode & !bits,
            _ => mode & !(places * 7) | bits,
        };
    }
    Some(mode)
}
