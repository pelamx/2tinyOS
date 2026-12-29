//! Lists files: ls [-lahrRS1dF] [NAME...]. Folders end with a slash.
#![no_std]
#![no_main]

mod sys;

use core::fmt::Write;
use sys::alloc::string::String;
use sys::alloc::vec::Vec;
use sys::{Entry, Options, Out};

fn main(args: &str) {
    let mut options = Options::new(
        args,
        "lahrRS1dFA",
        0,
        "ls [-l boyutla] [-a gizliler de] [-h okunaklı boyut] [-S boyuta göre] [-r ters] [-R alt klasörler] [-d] [ad...]",
    );
    if options.names.is_empty() {
        options.names.push(".".into());
    }
    let mut out = Out::default();
    // Files first, as if they were in one folder.
    let mut files = Vec::new();
    let mut folders = Vec::new();
    for name in &options.names {
        let is_folder = sys::is_folder(name);
        if is_folder && !options.has('d') {
            folders.push(name.as_str());
        } else if is_folder {
            files.push(Entry { name: name.clone(), size: 0 });
        } else {
            let (folder, last) = sys::split_path(name);
            let entry = sys::list(folder).ok().and_then(|list| list.into_iter().find(|entry| entry.name == last));
            match entry {
                Some(entry) => files.push(Entry { name: name.clone(), ..entry }),
                None => sys::complain(name, sys::fs::Error::NotFound),
            }
        }
    }
    let has_titles = options.names.len() > 1 || options.has('R');
    let mut is_first = files.is_empty();
    show(files, &options, &mut out);
    for folder in folders {
        let entries = match sys::list(folder) {
            Ok(entries) => entries,
            Err(error) => {
                sys::complain(folder, error);
                continue;
            }
        };
        let mut parts = sys::alloc::vec![""];
        if options.has('R') {
            parts.extend(entries.iter().map(|entry| entry.name.as_str()).filter(|name| name.ends_with('/')));
        }
        for part in parts {
            if !options.has('a') && !options.has('A') && part.split('/').any(|name| name.starts_with('.')) {
                continue;
            }
            if has_titles {
                let title = if part.is_empty() { folder.into() } else { sys::join(folder, part.trim_end_matches('/')) };
                let _ = writeln!(out, "{}{title}:", if is_first { "" } else { "\n" });
                is_first = false;
            }
            let inside = entries.iter().filter_map(|entry| {
                let name = entry.name.strip_prefix(part)?;
                let is_direct = !name.is_empty() && !name.trim_end_matches('/').contains('/');
                let is_shown = options.has('a') || options.has('A') || !name.starts_with('.');
                (is_direct && is_shown).then(|| Entry { name: name.into(), size: entry.size })
            });
            show(inside.collect(), &options, &mut out);
        }
    }
}

fn show(mut entries: Vec<Entry>, options: &Options, out: &mut Out) {
    if options.has('S') {
        entries.sort_by_key(|entry| core::cmp::Reverse(entry.size));
    }
    if options.has('r') {
        entries.reverse();
    }
    for Entry { name, size } in entries {
        if options.has('l') {
            let size: String = if options.has('h') { sys::human(size) } else { sys::alloc::format!("{size}") };
            let _ = write!(out, "{size}\t");
        }
        out.line(name.as_bytes());
    }
}
