//! Passes its input on and also writes it to files: COMMAND | tee [-a] FILE...
#![no_std]
#![no_main]

mod sys;

use sys::Options;
use sys::alloc::vec::Vec;

fn main(args: &str) {
    let options = Options::new(args, "a", 0, "<komut> | tee [-a sonuna ekler] [ad...]");
    let Ok(data) = sys::read_input(|_| false) else { options.fail() };
    let _ = sys::write(data);
    for name in &options.names {
        let mut result = Vec::new();
        if options.has('a') && sys::exists(name) {
            // A file that cannot be read must not be replaced.
            let Some(old) = sys::try_load(name) else { continue };
            result.extend_from_slice(old);
        }
        result.extend_from_slice(data);
        if let Err(error) = sys::write_file(name, &result) {
            sys::complain(name, error);
        }
    }
}
