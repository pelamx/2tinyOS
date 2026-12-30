//! Tells which file a command runs: which NAME...
#![no_std]
#![no_main]

mod sys;

use sys::Options;

fn main(args: &str) {
    let options = Options::new(args, "", 1, "which <komut>...");
    for name in &options.names {
        // The same list as in sh.rs.
        if ". : [ break cd continue exit false pwd read return set shift test true unset write".split(' ').any(|command| command == name) {
            println!("{name}: kabuğun kendi komutu");
        } else if !name.contains('/') && sys::exists(&sys::join("/bin", name)) {
            println!("/bin/{name}");
        } else if sys::exists(name) && !sys::is_folder(name) {
            println!("{name}");
        } else {
            eprintln!("{name}: bulunamadı");
        }
    }
}
