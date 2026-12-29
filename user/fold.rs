//! Breaks long lines: fold [-s] [-w WIDTH] FILE...
#![no_std]
#![no_main]

mod sys;

use sys::{Options, Out};

fn main(args: &str) {
    let options = Options::new(args, "<sw:", 1, "fold [-w <genişlik>] [-s boşluklardan böler] <ad>...");
    let width = options.number('w').unwrap_or(80);
    if width == 0 {
        options.fail();
    }
    let mut out = Out::default();
    for (name, data) in options.files() {
        let Ok(text) = str::from_utf8(data) else {
            eprintln!("{name}: metin değil");
            continue;
        };
        for mut line in text.lines() {
            while let Some((mut end, _)) = line.char_indices().nth(width) {
                if options.has('s')
                    && let Some(space) = line[..end].rfind(' ')
                {
                    end = space + 1;
                }
                out.line(line[..end].as_bytes());
                line = &line[end..];
            }
            out.line(line.as_bytes());
        }
    }
}
