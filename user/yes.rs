//! Prints a line until it is stopped: yes [TEXT]
#![no_std]
#![no_main]

mod sys;

fn main(args: &str) {
    let line = if args.is_empty() { "y".into() } else { sys::words(args).join(" ") };
    let mut lines = sys::alloc::string::String::new();
    while lines.len() < 1024 {
        lines.push_str(&line);
        lines.push('\n');
    }
    while sys::write(lines.as_bytes()).is_ok() {}
}
