//! Stops programs: kill NUMBER...
#![no_std]
#![no_main]

mod sys;

use sys::Options;

fn main(args: &str) {
    let options = Options::new(args, "", 1, "kill <görev no>...");
    for name in &options.names {
        match name.parse().ok().filter(|&id| sys::kill(id).is_ok()) {
            // Its memory is free only when it is gone.
            Some(id) => {
                sys::wait(id);
            }
            None => eprintln!("{name}: durdurulamaz"),
        }
    }
}
