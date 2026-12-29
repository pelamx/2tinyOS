//! Shows the bytes of a file: hex [-s START] [-n LENGTH] FILE
#![no_std]
#![no_main]

mod sys;

use core::fmt::Write;
use sys::{Options, Out};

fn main(args: &str) {
    let options = Options::new(args, "<s:n:", 1, "hex [-s <başlangıç>] [-n <uzunluk>] <ad>");
    let data = sys::load(&options.names[0]);
    let start = options.number('s').unwrap_or(0).min(data.len());
    let len = options.number('n').unwrap_or(usize::MAX).min(data.len() - start);
    let mut out = Out::default();
    for (i, line) in data[start..start + len].chunks(16).enumerate() {
        let _ = write!(out, "{:08x} ", start + i * 16);
        for byte in line {
            let _ = write!(out, " {byte:02x}");
        }
        let _ = write!(out, "{:1$}", "", (16 - line.len()) * 3 + 2);
        for &byte in line {
            out.put(&[if (b' '..0x7f).contains(&byte) { byte } else { b'.' }]);
        }
        out.put(b"\n");
    }
}
