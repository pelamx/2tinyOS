//! Removes a user: deluser [-r] NAME
#![no_std]
#![no_main]

mod accounts;
mod sha256;
mod sys;

use sys::Options;

fn main(args: &str) {
    let options = Options::new(args, "r", 1, "deluser [-r klasörüyle birlikte] <ad>");
    let name = &options.names[0];
    let mut accounts = accounts::all();
    let Some(at) = accounts.iter().position(|account| account.name == *name && account.id != 0) else {
        return eprintln!("{name}: böyle bir kullanıcı yok");
    };
    let account = accounts.remove(at);
    let mut result = accounts::save(&accounts).and_then(|()| accounts::set_password(name, None));
    // The next user may get the same number, and must not find programs with their rights.
    while result.is_ok() {
        match sys::tasks() {
            Ok(tasks) if tasks.iter().all(|task| task.user != account.id) => break,
            Ok(tasks) => tasks.iter().filter(|task| task.user == account.id).for_each(|task| {
                // One that is ending already cannot be stopped again.
                let _ = sys::kill(task.id);
            }),
            Err(error) => result = Err(error),
        }
        sys::sleep_ms(1);
    }
    if options.has('r') && result.is_ok() {
        result = sys::remove_folder(&account.home, true);
    } else if result.is_ok() && sys::is_folder(&account.home) {
        // The next user may get the same number, but not these files.
        result = sys::set_rights(&account.home, Some(0), None);
        println!("{} duruyor, artık root'un", account.home);
    }
    if let Err(error) = result {
        sys::complain(name, error);
    }
}
