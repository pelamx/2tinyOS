//! Takes the last part off paths: dirname PATH...
#![no_std]
#![no_main]

mod sys;

use sys::Options;

fn main(args: &str) {
    let options = Options::new(args, "", 1, "dirname <yol>...");
    for path in &options.names {
        let is_root = path.trim_end_matches('/').is_empty();
        println!("{}", if is_root { "/" } else { sys::split_path(path).0 });
    }
}
