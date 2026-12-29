//! Removes files and folders: rm [-rfiv] NAME...
#![no_std]
#![no_main]

mod sys;

use sys::Options;
use sys::fs::Error;

fn main(args: &str) {
    let options = Options::new(args, "rRfiv", 1, "rm [-r klasörleri de] [-f yoksa susar] [-i sorar] [-v yazar] <ad>...");
    for name in &options.names {
        let is_folder = sys::is_folder(name);
        if options.has('i') && !(is_folder || sys::exists(name)) {
            // Nothing to ask about; the error comes below.
        } else if options.has('i') {
            let _ = sys::write_message(sys::alloc::format!("{name} silinsin mi? (e/h) ").as_bytes());
            let key = sys::read_key();
            eprintln!("{}", key.map_or(' ', char::from));
            if !matches!(key, Some(b'e' | b'E' | b'y' | b'Y')) {
                continue;
            }
        }
        let result = if is_folder && (options.has('r') || options.has('R')) {
            sys::remove_folder(name, true)
        } else {
            sys::remove_file(name)
        };
        match result {
            Err(Error::NotFound) if options.has('f') => {}
            Err(error) => sys::complain(name, error),
            Ok(()) if options.has('v') => println!("silindi: {name}"),
            Ok(()) => {}
        }
    }
}
