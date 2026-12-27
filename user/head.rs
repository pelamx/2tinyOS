//! Prints the first lines of a file: head FILE [LINES]
#![no_std]
#![no_main]

mod sys;

fn main(args: &str) {
    let (name, count) = args.split_once(' ').unwrap_or((args, "10"));
    let Ok(count) = count.trim().parse() else {
        return println!("kullanım: head <ad> [satır sayısı]");
    };
    for line in sys::load(name).split_inclusive(|&byte| byte == b'\n').take(count) {
        let _ = sys::write(line);
    }
}
