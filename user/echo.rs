//! Prints its arguments: echo [-n] [-e] [TEXT...]
#![no_std]
#![no_main]

mod sys;

use sys::Out;

fn main(args: &str) {
    let words = sys::words(args);
    let is_option = |word: &&sys::alloc::string::String| {
        word.strip_prefix('-').is_some_and(|letters| !letters.is_empty() && letters.chars().all(|c| "neE".contains(c)))
    };
    let count = words.iter().take_while(is_option).count();
    let (options, words) = words.split_at(count);
    let has = |letter| options.iter().any(|option| option.contains(letter));
    let text = words.join(" ");
    let mut out = Out::default();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' && has('e') {
            sys::escape(&mut chars, &mut out);
        } else {
            out.put(c.encode_utf8(&mut [0; 4]).as_bytes());
        }
    }
    if !has('n') {
        out.put(b"\n");
    }
}
