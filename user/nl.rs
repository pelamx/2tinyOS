//! Numbers lines: nl [-b a|t|n] [-w WIDTH] [-s TEXT] [-v FIRST] FILE...
#![no_std]
#![no_main]

mod sys;

use core::fmt::Write;
use sys::{Options, Out};

fn main(args: &str) {
    let options = Options::new(args, "<b:w:s:v:", 1, "nl [-b a bütün satırlar | t boş olmayanlar] [-w <genişlik>] [-s <ayırıcı>] [-v <ilk no>] <ad>...");
    let has_all = match options.value('b') {
        Some("a") => true,
        None | Some("t") => false,
        _ => options.fail(),
    };
    let width = options.number('w').unwrap_or(6);
    let separator = options.value('s').unwrap_or("\t");
    let mut number = options.number('v').unwrap_or(1);
    let mut out = Out::default();
    for line in options.files().flat_map(|(_, data)| sys::lines(data)) {
        if has_all || !line.is_empty() {
            let _ = write!(out, "{number:width$}{separator}");
            number += 1;
        } else {
            let _ = write!(out, "{:1$}", "", width + separator.len());
        }
        out.line(line);
    }
}
