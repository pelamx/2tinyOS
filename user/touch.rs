//! Creates empty files if there are none: touch [-c] FILE...
#![no_std]
#![no_main]

mod sys;

use sys::Options;

fn main(args: &str) {
    let options = Options::new(args, "c", 1, "touch [-c oluşturmaz] <ad>...");
    for name in &options.names {
        if !options.has('c')
            && !sys::exists(name)
            && let Err(error) = sys::write_file(name, &[])
        {
            sys::complain(name, error);
        }
    }
}
