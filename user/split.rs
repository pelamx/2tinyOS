//! Cuts a file into pieces: split [-l LINES | -b BYTES] FILE [START OF NAMES]
#![no_std]
#![no_main]

mod sys;

use sys::Options;
use sys::alloc::format;
use sys::alloc::vec::Vec;

fn main(args: &str) {
    let options = Options::new(args, "<l:b:", 1, "split [-l <satır>] [-b <bayt>[k|m]] <ad> [parça adının başı]");
    let bytes = options.value('b').map(|text| {
        let number = text.trim_end_matches(['k', 'K', 'm', 'M']);
        let unit = match &text[number.len()..] {
            "" => 1,
            "k" | "K" => 1 << 10,
            "m" | "M" => 1 << 20,
            _ => options.fail(),
        };
        number.parse::<usize>().ok().and_then(|number| number.checked_mul(unit)).unwrap_or_else(|| options.fail())
    });
    let lines = options.number('l').unwrap_or(1000);
    if lines == 0 || bytes == Some(0) {
        options.fail();
    }
    let data = sys::load(&options.names[0]);
    let start = options.names.get(1).map_or("x", |start| start);
    let parts: Vec<&[u8]> = match bytes {
        Some(bytes) => data.chunks(bytes).collect(),
        None => {
            let mut rest = data;
            let mut parts = Vec::new();
            while !rest.is_empty() {
                let len = rest.split_inclusive(|&byte| byte == b'\n').take(lines).map(<[u8]>::len).sum();
                let (part, after) = rest.split_at(len);
                parts.push(part);
                rest = after;
            }
            parts
        }
    };
    if parts.len() > 26 * 26 {
        return eprintln!("en çok 676 parça olabilir");
    }
    for (i, part) in parts.into_iter().enumerate() {
        let letter = |i: usize| (b'a' + i as u8) as char;
        let name = format!("{start}{}{}", letter(i / 26), letter(i % 26));
        if let Err(error) = sys::write_file(&name, part) {
            return sys::complain(&name, error);
        }
    }
}
