//! Changes a password: passwd [NAME]
#![no_std]
#![no_main]

mod accounts;
mod sha256;
mod sys;

use sys::Options;
use sys::fs::Error;

fn main(args: &str) {
    let options = Options::new(args, "", 0, "passwd [kullanıcı]");
    // As in su, what counts is who started it.
    let user = sys::users().1;
    let accounts = accounts::all();
    let own = accounts::name_of(&accounts, user);
    let name = options.names.first().unwrap_or(&own);
    if user != 0 && *name != own {
        return sys::complain(name, Error::Denied);
    }
    if !accounts.iter().any(|account| account.name == *name) {
        return eprintln!("{name}: böyle bir kullanıcı yok");
    }
    if user != 0 {
        let Some(old) = accounts::ask("şimdiki parola: ", true) else { return };
        if !accounts::check(name, &old) {
            sys::sleep_ms(1000);
            return eprintln!("parola yanlış");
        }
    }
    let Some(password) = accounts::ask_new(name) else { return };
    match accounts::set_password(name, Some(&password)) {
        Ok(()) => println!("parola değişti"),
        Err(error) => sys::complain(name, error),
    }
}
