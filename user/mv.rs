//! Renames or moves files and folders: mv [-fnv] OLD... NEW
#![no_std]
#![no_main]

mod sys;

use sys::Options;

fn main(args: &str) {
    let options = Options::new(args, "fnv", 2, "mv [-f üstüne yazar (varsayılan)] [-n üstüne yazmaz] [-v yazar] <ad>... <yeni ad ya da klasör>");
    let Some((last, names)) = options.names.split_last() else { return };
    let is_folder = sys::is_folder(last);
    if names.len() > 1 && !is_folder {
        return sys::complain(last, sys::fs::Error::NoFolder);
    }
    for name in names {
        let new = if is_folder { sys::join(last, sys::split_path(name).1) } else { last.clone() };
        if options.has('n') && sys::exists(&new) {
            continue;
        }
        match sys::rename(name, last) {
            Err(error) => sys::complain(name, error),
            Ok(()) if options.has('v') => println!("{name} -> {new}"),
            Ok(()) => {}
        }
    }
}
