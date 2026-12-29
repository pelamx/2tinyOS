//! Prints files one after another: cat [-nbsE] FILE...
#![no_std]
#![no_main]

mod sys;

use core::fmt::Write;
use sys::{Options, Out};

fn main(args: &str) {
    let options = Options::new(args, "<nbsE", 1, "cat [-n satır no] [-b boş olmayanlara no] [-s boşları teke indir] [-E satır sonunda $] <ad>...");
    let mut out = Out::default();
    let mut number = 0;
    let mut was_empty = false;
    for (name, data) in options.files() {
        if data.contains(&0) && !sys::has_output() {
            eprintln!("{name}: metin değil");
            continue;
        }
        if !"nbsE".chars().any(|option| options.has(option)) {
            out.put(data);
            continue;
        }
        for line in data.split_inclusive(|&byte| byte == b'\n') {
            let text = line.strip_suffix(b"\n").unwrap_or(line);
            if options.has('s') && was_empty && text.is_empty() {
                continue;
            }
            was_empty = text.is_empty();
            if options.has('b') && !text.is_empty() || options.has('n') && !options.has('b') {
                number += 1;
                let _ = write!(out, "{number:6}\t");
            }
            out.put(text);
            if text.len() < line.len() {
                out.put(if options.has('E') { b"$\n" } else { b"\n" });
            }
        }
    }
}
