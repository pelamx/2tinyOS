//! Removes empty folders: rmdir [-v] NAME...
#![no_std]
#![no_main]

mod sys;

use sys::Options;

fn main(args: &str) {
    let options = Options::new(args, "v", 1, "rmdir [-v yazar] <klasör>...");
    for name in &options.names {
        match sys::remove_folder(name, false) {
            Err(error) => sys::complain(name, error),
            Ok(()) if options.has('v') => println!("silindi: {name}"),
            Ok(()) => {}
        }
    }
}
