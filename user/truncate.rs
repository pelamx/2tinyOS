//! Shortens files or lengthens them with zeros: truncate -s SIZE FILE...
#![no_std]
#![no_main]

mod sys;

use sys::Options;
use sys::alloc::vec::Vec;

fn main(args: &str) {
    let options = Options::new(args, "s:", 1, "truncate -s <bayt> <ad>...");
    let Some(size) = options.number('s') else { options.fail() };
    for name in &options.names {
        let mut data = if sys::exists(name) {
            match sys::try_load(name) {
                Some(data) => Vec::from(data),
                None => continue,
            }
        } else {
            Vec::new()
        };
        data.resize(size, 0);
        if let Err(error) = sys::write_file(name, &data) {
            sys::complain(name, error);
        }
    }
}
