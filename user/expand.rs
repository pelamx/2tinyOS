//! Turns tabs into spaces: expand [-t WIDTH] FILE...
#![no_std]
#![no_main]

mod sys;

use sys::{Options, Out};

fn main(args: &str) {
    let options = Options::new(args, "<t:", 1, "expand [-t <genişlik>] <ad>...");
    let width = options.number('t').unwrap_or(8);
    if width == 0 {
        options.fail();
    }
    let mut out = Out::default();
    for line in options.files().flat_map(|(_, data)| sys::lines(data)) {
        let mut column = 0;
        for &byte in line {
            if byte == b'\t' {
                let len = width - column % width;
                (0..len).for_each(|_| out.put(b" "));
                column += len;
            } else {
                out.put(&[byte]);
                // Only the first byte of a character counts.
                column += (byte & 0xc0 != 0x80) as usize;
            }
        }
        out.put(b"\n");
    }
}
