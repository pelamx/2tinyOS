//! Counts the lines, words and bytes of a file: wc FILE
#![no_std]
#![no_main]

mod sys;

fn main(name: &str) {
    let data = sys::load(name);
    let lines = data.iter().filter(|&&byte| byte == b'\n').count();
    let words = data.split(u8::is_ascii_whitespace).filter(|word| !word.is_empty()).count();
    println!("{lines} satır, {words} kelime, {} bayt", data.len());
}
