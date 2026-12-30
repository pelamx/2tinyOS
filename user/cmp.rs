//! Finds where two files differ: cmp [-l] FILE FILE. Prints nothing if they are equal.
#![no_std]
#![no_main]

mod sys;

use core::fmt::Write;
use sys::{Options, Out};

fn main(args: &str) {
    let options = Options::new(args, "l", 2, "cmp [-l bütün farklı baytlar] <ad> <ad>");
    let [a, b] = options.names.as_slice() else { options.fail() };
    let (first, second) = (sys::load(a), sys::load(b));
    if first != second {
        sys::set_status(1);
    }
    let mut differences = first.iter().zip(second).enumerate().filter(|(_, (a, b))| a != b);
    let mut out = Out::default();
    if options.has('l') {
        for (i, (a, b)) in differences {
            let _ = writeln!(out, "{:6} {a:3o} {b:3o}", i + 1);
        }
    } else if let Some((i, _)) = differences.next() {
        let line = first[..i].iter().filter(|&&byte| byte == b'\n').count() + 1;
        let _ = writeln!(out, "farklı: bayt {}, satır {line}", i + 1);
        return;
    }
    if first.len() != second.len() {
        let _ = writeln!(out, "{} daha kısa", if first.len() < second.len() { a } else { b });
    }
}
