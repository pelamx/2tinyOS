//! Prints the number and name of a user: id [NAME]
#![no_std]
#![no_main]

mod accounts;
mod sha256;
mod sys;

use sys::Options;

fn main(args: &str) {
    let options = Options::new(args, "", 0, "id [kullanıcı]");
    let own = sys::users().0;
    let accounts = accounts::all();
    match options.names.first() {
        None => println!("{}({})", own, accounts::name_of(&accounts, own)),
        Some(name) => match accounts.iter().find(|account| account.name == *name) {
            Some(account) => println!("{}({name})", account.id),
            None => eprintln!("{name}: böyle bir kullanıcı yok"),
        },
    }
}
