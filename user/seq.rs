//! Counts: seq [-w] [-s TEXT] [FIRST [STEP]] LAST
#![no_std]
#![no_main]

mod sys;

use core::fmt::Write;
use sys::{Options, Out};

fn main(args: &str) {
    let options = Options::new(args, "ws:", 1, "seq [-w eşit genişlik] [-s <ayırıcı>] [ilk [adım]] <son>");
    let number = |name: &str| name.parse::<i64>().unwrap_or_else(|_| options.fail());
    let (first, step, last) = match options.names.as_slice() {
        [last] => (1, 1, number(last)),
        [first, last] => (number(first), 1, number(last)),
        [first, step, last] => (number(first), number(step), number(last)),
        _ => options.fail(),
    };
    if step == 0 {
        options.fail();
    }
    let len = |number: i64| sys::alloc::format!("{number}").len();
    let width = if options.has('w') { len(first).max(len(last)) } else { 0 };
    let separator = options.value('s').unwrap_or("\n").replace("\\n", "\n").replace("\\t", "\t");
    let mut out = Out::default();
    let mut next = Some(first);
    while let Some(number) = next.filter(|&number| if step > 0 { number <= last } else { number >= last }) {
        if number != first {
            out.put(separator.as_bytes());
        }
        let _ = write!(out, "{number:0width$}");
        next = number.checked_add(step);
    }
    if if step > 0 { first <= last } else { first >= last } {
        out.put(b"\n");
    }
}
