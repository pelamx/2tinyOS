//! Prints the readable parts of any file: strings [-n LENGTH] FILE...
#![no_std]
#![no_main]

mod sys;

use sys::{Options, Out};

fn main(args: &str) {
    let options = Options::new(args, "<n:#", 1, "strings [-n <en az uzunluk>] <ad>...");
    let least = options.number('n').unwrap_or(4).max(1);
    let is_readable = |byte: &u8| (b' '..0x7f).contains(byte) || *byte == b'\t';
    let mut out = Out::default();
    for (_, data) in options.files() {
        data.split(|byte| !is_readable(byte)).filter(|text| text.len() >= least).for_each(|text| out.line(text));
    }
}
