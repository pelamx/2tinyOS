//! Adds up the sizes of files: du [-sah] [NAME...]. The sizes are in bytes.
#![no_std]
#![no_main]

mod sys;

use core::fmt::Write;
use sys::{Options, Out};

fn main(args: &str) {
    let mut options = Options::new(args, "sah", 0, "du [-s yalnızca toplam] [-a dosyalar da] [-h okunaklı boyut] [ad...]");
    if options.names.is_empty() {
        options.names.push(".".into());
    }
    let mut out = Out::default();
    let mut show = |size: usize, name: &str| {
        let _ = if options.has('h') { write!(out, "{}", sys::human(size)) } else { write!(out, "{size}") };
        let _ = writeln!(out, "\t{name}");
    };
    for folder in &options.names {
        if !sys::is_folder(folder) {
            if let Some(data) = sys::try_load(folder) {
                show(data.len(), folder);
            }
            continue;
        }
        let entries = sys::list(folder).unwrap_or_default();
        let total = |start: &str| entries.iter().filter(|e| e.name.starts_with(start)).map(|e| e.size).sum();
        for entry in entries.iter().filter(|_| !options.has('s')) {
            if entry.name.ends_with('/') {
                show(total(&entry.name), sys::join(folder, &entry.name).trim_end_matches('/'));
            } else if options.has('a') {
                show(entry.size, &sys::join(folder, &entry.name));
            }
        }
        show(total(""), folder);
    }
}
