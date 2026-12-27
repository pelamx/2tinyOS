//! Prints the lines that contain a text: grep TEXT FILE. The text may contain spaces.
#![no_std]
#![no_main]

mod sys;

fn main(args: &str) {
    let Some((text, name)) = args.rsplit_once(' ') else {
        return println!("kullanım: grep <yazı> <ad>");
    };
    let text = text.trim().as_bytes();
    for line in sys::load(name).split(|&byte| byte == b'\n') {
        if !text.is_empty() && line.windows(text.len()).any(|part| part == text) {
            let _ = sys::write(line);
            println!();
        }
    }
}
