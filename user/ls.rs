//! Lists files: ls [-lahrRSt1dF] [NAME...]. Folders end with a slash.
#![no_std]
#![no_main]

mod accounts;
mod calendar;
mod sha256;
mod sys;

use core::fmt::Write;
use sys::alloc::string::String;
use sys::alloc::vec::Vec;
use sys::{Entry, Options, Out};

fn main(args: &str) {
    let mut options = Options::new(
        args,
        "lahrRSt1dFA",
        0,
        "ls [-l izin, sahip, boyut ve tarihle] [-a gizliler de] [-h okunaklı boyut] [-S boyuta göre] [-t yeniler önce] [-r ters] [-R alt klasörler] [-d] [ad...]",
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
            files.extend(sys::entry(name).map(|entry| Entry { name: name.clone(), ..entry }));
        } else {
            match sys::entry(name) {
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
                (is_direct && is_shown).then(|| Entry { name: name.into(), ..*entry })
            });
            show(inside.collect(), &options, &mut out);
        }
    }
}

fn show(mut entries: Vec<Entry>, options: &Options, out: &mut Out) {
    if options.has('S') {
        entries.sort_by_key(|entry| core::cmp::Reverse(entry.size));
    }
    if options.has('t') {
        entries.sort_by_key(|entry| core::cmp::Reverse(entry.time));
    }
    if options.has('r') {
        entries.reverse();
    }
    let accounts = if options.has('l') { accounts::all() } else { Vec::new() };
    for Entry { name, size, time, rights } in entries {
        if options.has('l') {
            let size: String = if options.has('h') { sys::human(size) } else { sys::alloc::format!("{size}") };
            let kind = if name.ends_with('/') { 'd' } else { '-' };
            let owner = accounts::name_of(&accounts, rights.owner);
            let _ = write!(out, "{kind}{}\t{owner}\t{size}\t", sys::mode_text(rights.mode));
            calendar::show("%F %H:%M\t", time as i64, out);
        }
        out.line(name.as_bytes());
    }
}
