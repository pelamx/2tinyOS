//! Prints the start of files: head [-qv] [-n LINES | -c BYTES] FILE...
#![no_std]
#![no_main]

mod sys;

use core::fmt::Write;
use sys::{Options, Out};

fn main(args: &str) {
    let options = Options::new(args, "<n:c:qv#", 1, "head [-n <satır>] [-c <bayt>] [-q başlıksız] [-v başlıklı] <ad>...");
    let (lines, bytes) = (options.number('n').unwrap_or(10), options.number('c'));
    let mut out = Out::default();
    let mut is_first = true;
    for name in &options.names {
        // Stops reading in time, so that the program that writes may go on forever.
        let data = if name == "-" && sys::has_input() {
            let is_enough = |data: &[u8]| match bytes {
                Some(bytes) => data.len() >= bytes,
                None => data.iter().filter(|&&byte| byte == b'\n').count() >= lines,
            };
            sys::read_input(is_enough).ok()
        } else {
            sys::try_load(name)
        };
        let Some(data) = data else { continue };
        if options.has('v') || options.names.len() > 1 && !options.has('q') {
            let _ = writeln!(out, "{}==> {name} <==", if is_first { "" } else { "\n" });
            is_first = false;
        }
        let len = match bytes {
            Some(bytes) => bytes.min(data.len()),
            None => data.split_inclusive(|&byte| byte == b'\n').take(lines).map(<[u8]>::len).sum(),
        };
        out.put(&data[..len]);
    }
}
