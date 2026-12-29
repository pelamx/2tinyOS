//! Drops lines equal to the one before them: uniq [-cdui] FILE
#![no_std]
#![no_main]

mod sys;

use core::fmt::Write;
use sys::alloc::vec::Vec;
use sys::{Options, Out};

fn main(args: &str) {
    let options = Options::new(args, "<cdui", 1, "uniq [-c kaç kez] [-d yalnızca yinelenenler] [-u yalnızca tekler] [-i harf büyüklüğüne bakmaz] <ad>");
    let mut out = Out::default();
    let is_same = |a: &&[u8], b: &&[u8]| if options.has('i') { a.eq_ignore_ascii_case(b) } else { a == b };
    let lines: Vec<&[u8]> = sys::lines(sys::load(&options.names[0])).collect();
    for group in lines.chunk_by(is_same) {
        if options.has('d') && group.len() == 1 || options.has('u') && group.len() > 1 {
            continue;
        }
        if options.has('c') {
            let _ = write!(out, "{:7} ", group.len());
        }
        out.line(group[0]);
    }
}
