//! Prints every line backwards: rev FILE...
#![no_std]
#![no_main]

mod sys;

use sys::alloc::string::String;
use sys::{Options, Out};

fn main(args: &str) {
    let options = Options::new(args, "<", 1, "rev <ad>...");
    let mut out = Out::default();
    for (name, data) in options.files() {
        let Ok(text) = str::from_utf8(data) else {
            eprintln!("{name}: metin değil");
            continue;
        };
        for line in text.lines() {
            out.line(line.chars().rev().collect::<String>().as_bytes());
        }
    }
}
