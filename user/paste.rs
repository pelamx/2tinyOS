//! Joins the lines of files: paste [-s] [-d X] FILE...
#![no_std]
#![no_main]

mod sys;

use sys::alloc::vec::Vec;
use sys::{Options, Out};

fn main(args: &str) {
    let options = Options::new(args, "<sd:", 1, "paste [-d <ayırıcılar>] [-s her dosyayı tek satıra] <ad>...");
    let separators: Vec<char> = options.value('d').unwrap_or("\t").replace("\\t", "\t").replace("\\n", "\n").chars().collect();
    let mut out = Out::default();
    let mut join = |parts: &mut dyn Iterator<Item = &[u8]>| {
        for (i, part) in parts.enumerate() {
            if i > 0 && !separators.is_empty() {
                out.put(separators[(i - 1) % separators.len()].encode_utf8(&mut [0; 4]).as_bytes());
            }
            out.put(part);
        }
        out.put(b"\n");
    };
    let files: Vec<Vec<&[u8]>> = options.files().map(|(_, data)| sys::lines(data).collect()).collect();
    if options.has('s') {
        return files.iter().for_each(|lines| join(&mut lines.iter().copied()));
    }
    for i in 0..files.iter().map(Vec::len).max().unwrap_or(0) {
        join(&mut files.iter().map(|lines| lines.get(i).copied().unwrap_or(&[])));
    }
}
