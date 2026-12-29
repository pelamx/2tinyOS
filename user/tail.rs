//! Prints the end of files: tail [-qv] [-n LINES | -c BYTES] FILE... With +N it starts at line or byte N.
#![no_std]
#![no_main]

mod sys;

use core::fmt::Write;
use sys::{Options, Out};

fn main(args: &str) {
    let options = Options::new(args, "<n:c:qv#", 1, "tail [-n [+]<satır>] [-c [+]<bayt>] [-q başlıksız] [-v başlıklı] <ad>...");
    let is_bytes = options.has('c');
    let value = options.value(if is_bytes { 'c' } else { 'n' }).unwrap_or("10");
    let is_from_start = value.starts_with('+');
    let Ok(count) = value.trim_start_matches('+').parse::<usize>() else { options.fail() };
    let mut out = Out::default();
    let mut is_first = true;
    for (name, data) in options.files() {
        if options.has('v') || options.names.len() > 1 && !options.has('q') {
            let _ = writeln!(out, "{}==> {name} <==", if is_first { "" } else { "\n" });
            is_first = false;
        }
        let lines = data.split_inclusive(|&byte| byte == b'\n').map(<[u8]>::len);
        let start = match (is_bytes, is_from_start) {
            (true, true) => count.saturating_sub(1).min(data.len()),
            (true, false) => data.len().saturating_sub(count),
            (false, true) => lines.take(count.saturating_sub(1)).sum(),
            (false, false) => data.len() - lines.rev().take(count).sum::<usize>(),
        };
        out.put(&data[start..]);
    }
}
