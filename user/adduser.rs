//! Adds a user with a password and a folder in /home: adduser NAME
#![no_std]
#![no_main]

mod accounts;
mod sha256;
mod sys;

use accounts::Account;
use sys::Options;
use sys::alloc::format;
use sys::fs::Error;

fn main(args: &str) {
    let options = Options::new(args, "", 1, "adduser <ad>");
    let name = &options.names[0];
    if sys::users().0 != 0 {
        return eprintln!("yalnızca yönetici kullanıcı ekler: su -c \"adduser {name}\"");
    }
    let mut accounts = accounts::all();
    let is_fine = name.len() <= 30
        && name.starts_with(|c: char| c.is_ascii_lowercase())
        && name.bytes().all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_'));
    if !is_fine {
        return eprintln!("ad küçük harfle başlar; a-z, 0-9, - ve _ içerebilir");
    }
    if accounts.iter().any(|account| account.name == *name) {
        return eprintln!("{name}: bu kullanıcı zaten var");
    }
    // From the first user on there is a login, so root needs a password first.
    if !accounts::has_password("root") {
        println!("Bundan sonra sistem açılırken ad ve parola sorulacak.\nroot yöneticidir: her şeyi yapabilir.");
        let Some(password) = accounts::ask_new("root") else { return };
        if let Err(error) = make("/etc").and_then(|()| accounts::set_password("root", Some(&password))) {
            return sys::complain("/etc", error);
        }
    }
    let Some(password) = accounts::ask_new(name) else { return };
    let home = format!("/home/{name}");
    let id = accounts.iter().map(|account| account.id).max().unwrap_or(0).max(999) + 1;
    accounts.push(Account { name: name.clone(), id, home: home.clone() });
    let result = accounts::set_password(name, Some(&password))
        .and_then(|()| make("/home"))
        .and_then(|()| make(&home))
        .and_then(|()| sys::set_rights(&home, Some(id), Some(0o700)))
        // Last, because this makes the user exist.
        .and_then(|()| accounts::save(&accounts));
    match result {
        Ok(()) => println!("{name} eklendi, klasörü {home}. Geçmek için: su {name}"),
        Err(error) => sys::complain(name, error),
    }
}

fn make(folder: &str) -> Result<(), Error> {
    if sys::is_folder(folder) { Ok(()) } else { sys::make_folder(folder) }
}
