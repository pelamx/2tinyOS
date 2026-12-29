//! Prints a file as Base64, or decodes it: base64 [-d] [-w WIDTH] FILE
#![no_std]
#![no_main]

mod sys;

use sys::{Options, Out};

const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn main(args: &str) {
    let options = Options::new(args, "<dDw:", 1, "base64 [-d çözer] [-w <satır uzunluğu, 0 bölmez>] <ad>");
    let data = sys::load(&options.names[0]);
    let mut out = Out::default();
    if options.has('d') || options.has('D') {
        return decode(data, &mut out);
    }
    let width = options.number('w').unwrap_or(76);
    let mut column = 0;
    for part in data.chunks(3) {
        let mut bytes = [0; 4];
        bytes[1..1 + part.len()].copy_from_slice(part);
        let bits = u32::from_be_bytes(bytes) as usize;
        let mut text = [18, 12, 6, 0].map(|shift| DIGITS[bits >> shift & 63]);
        text[part.len() + 1..].fill(b'=');
        for digit in text {
            if width > 0 && column == width {
                out.put(b"\n");
                column = 0;
            }
            out.put(&[digit]);
            column += 1;
        }
    }
    if column > 0 {
        out.put(b"\n");
    }
}

fn decode(data: &[u8], out: &mut Out) {
    let (mut bits, mut count) = (0, 0);
    for byte in data.trim_ascii_end().iter().filter(|byte| !byte.is_ascii_whitespace()) {
        if *byte == b'=' {
            return;
        }
        let Some(digit) = DIGITS.iter().position(|digit| digit == byte) else {
            out.put(b"\n");
            out.flush();
            return eprintln!("Base64 değil");
        };
        bits = (bits & 0xff) << 6 | digit;
        count += 6;
        if count >= 8 {
            count -= 8;
            out.put(&[(bits >> count) as u8]);
        }
    }
}
