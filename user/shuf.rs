//! Prints lines in random order: shuf [-n COUNT] FILE, shuf -i FIRST-LAST, shuf -e WORD...
#![no_std]
#![no_main]

mod sys;

use core::arch::asm;
use sys::alloc::format;
use sys::alloc::string::String;
use sys::alloc::vec::Vec;
use sys::{Options, Out};

fn main(args: &str) {
    let options = Options::new(args, "n:i:e", 0, "shuf [-n <kaç tane>] <ad>, shuf -i <ilk>-<son>, shuf -e <kelime>...");
    let mut lines: Vec<String> = if let Some(range) = options.value('i') {
        let range = range.split_once('-').and_then(|(first, last)| Some((first.parse().ok()?, last.parse().ok()?)));
        let Some((first, last)) = range else { options.fail() };
        (first..=last).map(|number: usize| format!("{number}")).collect()
    } else if options.has('e') {
        options.names.clone()
    } else {
        let name = match options.names.first() {
            Some(name) => name,
            None if sys::has_input() => "-",
            None => options.fail(),
        };
        let data = sys::load(name);
        if data.contains(&0) && !sys::has_output() {
            return eprintln!("{name}: metin değil");
        }
        sys::lines(data).map(|line| String::from_utf8_lossy(line).into()).collect()
    };
    // Good enough for shuffling, not for secrets.
    let mut state = sys::time().unwrap_or(0) as u64 ^ clock();
    for i in (1..lines.len()).rev() {
        state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut value = state;
        value = (value ^ value >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        value = (value ^ value >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
        value ^= value >> 31;
        lines.swap(i, (value % (i as u64 + 1)) as usize);
    }
    let mut out = Out::default();
    lines.iter().take(options.number('n').unwrap_or(usize::MAX)).for_each(|line| out.line(line.as_bytes()));
}

fn clock() -> u64 {
    let time;
    // SAFETY: only reads the clock.
    unsafe { asm!("rdtime {}", out(reg) time) };
    time
}
