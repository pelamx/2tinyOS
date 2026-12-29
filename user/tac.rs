//! Prints the lines of files in reverse order: tac FILE...
#![no_std]
#![no_main]

mod sys;

use sys::{Options, Out};

fn main(args: &str) {
    let options = Options::new(args, "<", 1, "tac <ad>...");
    let mut out = Out::default();
    for (_, data) in options.files() {
        sys::lines(data).rev().for_each(|line| out.line(line));
    }
}
