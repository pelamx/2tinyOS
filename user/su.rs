//! Starts a shell or one command as another user: su [-c COMMANDS] [NAME]. Without a name it is root.
#![no_std]
#![no_main]

mod accounts;
mod sha256;
mod sys;

use sys::Options;

fn main(args: &str) {
    let options = Options::new(args, "c:", 0, "su [-c <komutlar>] [kullanıcı]  (ad yazmazsan root, yani yönetici)");
    let name = options.names.first().map_or("root", |name| name.as_str());
    // Root needs no password. This program itself has root's rights, so what counts is who started it.
    if sys::users().1 != 0 {
        let Some(password) = accounts::ask("parola: ", true) else {
            return eprintln!("parola okunamadı");
        };
        if !accounts::check(name, &password) {
            sys::sleep_ms(1000);
            return eprintln!("parola yanlış");
        }
    }
    let Some(account) = accounts::all().into_iter().find(|account| account.name == name) else {
        return eprintln!("{name}: böyle bir kullanıcı yok");
    };
    if let Err(error) = sys::set_user(account.id) {
        return sys::complain(name, error);
    }
    match options.value('c') {
        Some(commands) => accounts::run_shell(&["-c".into(), commands.into()]),
        None => accounts::run_shell(&[]),
    }
}
