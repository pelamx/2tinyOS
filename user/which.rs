//! Tells which file a command runs: which NAME...
#![no_std]
#![no_main]

mod sys;

use sys::Options;

fn main(args: &str) {
    let options = Options::new(args, "", 1, "which <komut>...");
    for name in &options.names {
        // The same list as in src/shell.rs.
        if "uptime mem ps run kill shutdown write cd pwd".split(' ').any(|command| command == name) {
            println!("{name}: kabuğun kendi komutu");
        } else if sys::exists(name) && !sys::is_folder(name) {
            println!("{name}");
        } else if !name.contains('/') && sys::exists(&sys::join("/bin", name)) {
            println!("/bin/{name}");
        } else {
            eprintln!("{name}: bulunamadı");
        }
    }
}
