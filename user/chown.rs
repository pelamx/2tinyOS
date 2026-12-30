//! Gives files to another user: chown [-R] NAME FILE...
#![no_std]
#![no_main]

mod accounts;
mod sha256;
mod sys;

use sys::Options;

fn main(args: &str) {
    let options = Options::new(args, "R", 2, "chown [-R klasörün içindekiler de] <kullanıcı> <ad>...");
    let (name, files) = (&options.names[0], &options.names[1..]);
    let Some(account) = accounts::all().into_iter().find(|account| account.name == *name) else {
        return eprintln!("{name}: böyle bir kullanıcı yok");
    };
    for path in sys::with_inside(files, options.has('R')) {
        if let Err(error) = sys::set_rights(&path, Some(account.id), None) {
            sys::complain(&path, error);
        }
    }
}
