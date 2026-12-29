//! Sets the time of files to now and creates empty ones if there are none: touch [-c] FILE...
#![no_std]
#![no_main]

mod sys;

use sys::Options;

fn main(args: &str) {
    let options = Options::new(args, "c", 1, "touch [-c oluşturmaz] <ad>...");
    for name in &options.names {
        let result = if sys::exists(name) || sys::is_folder(name) {
            sys::set_time(name, sys::time().unwrap_or(0))
        } else if options.has('c') {
            Ok(())
        } else {
            sys::write_file(name, &[])
        };
        if let Err(error) = result {
            sys::complain(name, error);
        }
    }
}
