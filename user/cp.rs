//! Copies files and folders: cp [-rfnv] OLD... NEW
#![no_std]
#![no_main]

mod sys;

use sys::Options;
use sys::fs::Error;

fn main(args: &str) {
    let options = Options::new(args, "rRafnv", 2, "cp [-r klasörleri de] [-f üstüne yazar (varsayılan)] [-n üstüne yazmaz] [-v yazar] <ad>... <yeni ad ya da klasör>");
    let Some((last, names)) = options.names.split_last() else { return };
    let is_folder = sys::is_folder(last);
    if names.len() > 1 && !is_folder {
        return sys::complain(last, sys::fs::Error::NoFolder);
    }
    // One place for all files, so many files need no more memory than the biggest.
    let buffer = sys::memory();
    let mut copy = |old: &str, new: &str| {
        if options.has('n') && sys::exists(new) {
            return;
        }
        let result = sys::read_file(old, buffer).and_then(|size| sys::write_file(new, &buffer[..size]));
        match result {
            Err(error) => eprintln!("{old} -> {new}: {}", error.text()),
            Ok(()) if options.has('v') => println!("{old} -> {new}"),
            Ok(()) => {}
        }
    };
    for name in names {
        let base = sys::split_path(name).1;
        let new = if is_folder && !matches!(base, "" | "." | "..") { sys::join(last, base) } else { last.clone() };
        if !sys::is_folder(name) {
            copy(name, &new);
            continue;
        }
        if !['r', 'R', 'a'].iter().any(|&option| options.has(option)) {
            eprintln!("{name}: bu bir klasör (cp -r kullan)");
            continue;
        }
        // The list is made before anything is copied, so a copy inside the folder itself ends too.
        let entries = match sys::list(name) {
            Ok(entries) => entries,
            Err(error) => {
                sys::complain(name, error);
                continue;
            }
        };
        let make = |folder: &str| match sys::make_folder(folder) {
            Ok(()) | Err(Error::IsFolder) => true,
            Err(error) => {
                sys::complain(folder, error);
                false
            }
        };
        if !make(&new) {
            continue;
        }
        for entry in entries {
            let to = sys::join(&new, &entry.name);
            if !entry.name.ends_with('/') {
                copy(&sys::join(name, &entry.name), &to);
            } else if !make(to.trim_end_matches('/')) {
                break;
            }
        }
    }
}
