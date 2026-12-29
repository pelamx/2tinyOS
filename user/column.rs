//! Lines up the fields of a file as a table: column [-s X] FILE...
#![no_std]
#![no_main]

mod sys;

use sys::alloc::vec::Vec;
use sys::{Options, Out};

fn main(args: &str) {
    let options = Options::new(args, "<ts:", 1, "column [-t tablo (varsayılan)] [-s <ayırıcılar>] <ad>...");
    let mut rows: Vec<Vec<&str>> = Vec::new();
    for (name, data) in options.files() {
        let Ok(text) = str::from_utf8(data) else {
            eprintln!("{name}: metin değil");
            continue;
        };
        rows.extend(text.lines().filter(|line| !line.trim().is_empty()).map(|line| match options.value('s') {
            Some(separators) => line.split(|c| separators.contains(c)).collect(),
            None => line.split_whitespace().collect(),
        }));
    }
    let width = |column: usize| rows.iter().filter_map(|row| row.get(column)).map(|cell| cell.chars().count()).max();
    let widths: Vec<usize> = (0..).map_while(width).collect();
    let mut out = Out::default();
    for row in &rows {
        for (i, cell) in row.iter().enumerate() {
            out.put(cell.as_bytes());
            if i + 1 < row.len() {
                (cell.chars().count()..widths[i] + 2).for_each(|_| out.put(b" "));
            }
        }
        out.put(b"\n");
    }
}
