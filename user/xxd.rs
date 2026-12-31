//! Shows bytes in hexadecimal and turns that back into bytes: xxd [-pu] [-s START] [-l LENGTH] [-c N] [-g N] FILE, xxd -r [-p] FILE
#![no_std]
#![no_main]

mod sys;

use core::fmt::Write;
use sys::alloc::vec::Vec;
use sys::{Options, Out};

/// The most zeros that -r puts where the addresses leave something out.
// shortcut: 16 MB, because the result is built in memory; matters for bigger sparse files
const MOST_ZEROS: usize = 16 << 20;

fn main(args: &str) {
    let options = Options::new(args, "<s:l:c:g:pur", 1, "xxd [-s <başlangıç>] [-l <uzunluk>] [-c <satırdaki bayt>] [-g <gruptaki bayt>] [-u büyük harf] [-p yalnızca baytlar] <ad>\n  -r onaltılıktan geri çevirir (-r -p: yalnızca baytlardan); sayılar 0x10 gibi de yazılabilir");
    let [name] = options.names.as_slice() else { options.fail() };
    let number = |letter, missing| match options.value(letter) {
        Some(text) => match text.strip_prefix("0x") {
            Some(digits) => usize::from_str_radix(digits, 16).ok(),
            None => text.parse().ok(),
        }
        .unwrap_or_else(|| options.fail()),
        None => missing,
    };
    let is_plain = options.has('p');
    let columns = number('c', if is_plain { 30 } else { 16 });
    let group = match number('g', 2) {
        0 => columns,
        group => group,
    };
    let (start, len) = (number('s', 0), number('l', usize::MAX));
    if columns == 0 {
        options.fail();
    }
    let data = sys::load(name);
    let mut out = Out::default();
    if options.has('r') {
        match restore(data, is_plain) {
            Ok(bytes) => out.put(&bytes),
            Err(line) => {
                eprintln!("{name}: satır {line} hatalı");
                sys::set_status(1);
            }
        }
        return;
    }
    let start = start.min(data.len());
    let shown = &data[start..start + len.min(data.len() - start)];
    let put = |out: &mut Out, byte: u8| {
        let _ = if options.has('u') { write!(out, "{byte:02X}") } else { write!(out, "{byte:02x}") };
    };
    for (i, line) in shown.chunks(columns).enumerate() {
        if is_plain {
            line.iter().for_each(|&byte| put(&mut out, byte));
            out.put(b"\n");
            continue;
        }
        let _ = write!(out, "{:08x}:", start + i * columns);
        for i in 0..columns {
            if i % group == 0 {
                out.put(b" ");
            }
            match line.get(i) {
                Some(&byte) => put(&mut out, byte),
                None => out.put(b"  "),
            }
        }
        out.put(b"  ");
        for &byte in line {
            out.put(&[if (b' '..0x7f).contains(&byte) { byte } else { b'.' }]);
        }
        out.put(b"\n");
    }
}

/// The bytes that the lines stand for, or the number of a line that is wrong.
fn restore(data: &[u8], is_plain: bool) -> Result<Vec<u8>, usize> {
    let mut bytes = Vec::new();
    for (i, line) in sys::lines(data).enumerate() {
        let line = line.trim_ascii();
        if line.is_empty() {
            continue;
        }
        restore_line(line, is_plain, &mut bytes).ok_or(i + 1)?;
    }
    Ok(bytes)
}

fn restore_line(line: &[u8], is_plain: bool, bytes: &mut Vec<u8>) -> Option<()> {
    let mut at = bytes.len();
    let mut digits = line;
    if !is_plain {
        let colon = line.iter().position(|&byte| byte == b':')?;
        at = usize::from_str_radix(str::from_utf8(&line[..colon]).ok()?, 16).ok()?;
        digits = line[colon + 1..].trim_ascii_start();
        // Two spaces end the bytes; what follows is only for people.
        let end = digits.windows(2).position(|pair| pair == b"  ");
        digits = &digits[..end.unwrap_or(digits.len())];
    }
    if at.saturating_sub(bytes.len()) > MOST_ZEROS {
        return None;
    }
    let digits: Vec<u8> = digits.iter().filter(|&&byte| byte != b' ').copied().collect();
    for pair in digits.chunks(2) {
        let [high, low] = pair else { return None };
        let byte = (char::from(*high).to_digit(16)? << 4 | char::from(*low).to_digit(16)?) as u8;
        if at >= bytes.len() {
            bytes.resize(at + 1, 0);
        }
        bytes[at] = byte;
        at += 1;
    }
    Some(())
}
