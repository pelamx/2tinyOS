//! Takes the folders off a path: basename PATH [ENDING]
#![no_std]
#![no_main]

mod sys;

use sys::Options;

fn main(args: &str) {
    let options = Options::new(args, "", 1, "basename <yol> [atılacak son]");
    let name = sys::split_path(&options.names[0]).1;
    let name = if name.is_empty() { "/" } else { name };
    let ending = options.names.get(1).map_or("", |ending| ending);
    println!("{}", name.strip_suffix(ending).filter(|name| !name.is_empty()).unwrap_or(name));
}
