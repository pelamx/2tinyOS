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
        // A copy of a program can be started, and a copy of a secret is one.
        let entry = if sys::exists(new) { None } else { sys::entry(old) };
        let mode = entry.map(|entry| entry.rights.mode & 0o777).filter(|&mode| mode != 0o644);
        let mut result = sys::read_file(old, buffer).and_then(|size| {
            if mode.is_some() {
                // It must be closed to others before anything is in it.
                sys::write_file(new, &[])?;
                sys::set_rights(new, None, Some(0o600))?;
            }
            sys::write_file(new, &buffer[..size])
        });
        if mode.is_some() && result.is_ok() {
            result = sys::set_rights(new, None, mode);
        }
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
        let mut modes: sys::alloc::vec::Vec<_> = sys::entry(name).map(|entry| (new.clone(), entry.rights.mode)).into_iter().collect();
        // Closed from the start, so that nobody looks in before the end.
        let _ = sys::set_rights(&new, None, Some(0o700));
        for entry in entries {
            let to = sys::join(&new, &entry.name);
            if !entry.name.ends_with('/') {
                copy(&sys::join(name, &entry.name), &to);
            } else {
                let to = to.trim_end_matches('/');
                if !make(to) {
                    break;
                }
                modes.push((to.into(), entry.rights.mode));
            }
        }
        // The folders inside first, because the ones around them may close the way.
        for (folder, mode) in modes.iter().rev() {
            let _ = sys::set_rights(folder, None, Some(mode & 0o777));
        }
    }
}
