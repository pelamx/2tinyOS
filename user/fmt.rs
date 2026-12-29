//! Fills lines up to a width, paragraph by paragraph: fmt [-w WIDTH] FILE...
#![no_std]
#![no_main]

mod sys;

use sys::{Options, Out};

fn main(args: &str) {
    let options = Options::new(args, "<w:", 1, "fmt [-w <genişlik>] <ad>...");
    let width = options.number('w').unwrap_or(75);
    let mut out = Out::default();
    for (name, data) in options.files() {
        let Ok(text) = str::from_utf8(data) else {
            eprintln!("{name}: metin değil");
            continue;
        };
        let mut column = 0;
        for line in text.lines() {
            if line.trim().is_empty() {
                out.put(if column > 0 { b"\n\n" } else { b"\n" });
                column = 0;
            }
            for word in line.split_whitespace() {
                let len = word.chars().count();
                if column > 0 && column + 1 + len > width {
                    out.put(b"\n");
                    column = 0;
                } else if column > 0 {
                    out.put(b" ");
                    column += 1;
                }
                out.put(word.as_bytes());
                column += len;
            }
        }
        if column > 0 {
            out.put(b"\n");
        }
    }
}
