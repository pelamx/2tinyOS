//! Asks who is there and starts a shell for them. The kernel starts it as soon as there are users.
#![no_std]
#![no_main]

mod accounts;
mod sha256;
mod sys;


fn main(_: &str) {
    let account = loop {
        println!();
        // Without a keyboard this would otherwise go round without a pause.
        sys::sleep_ms(50);
        let Some(name) = accounts::ask("kullanıcı: ", false) else { continue };
        let Some(password) = accounts::ask("parola: ", true) else { continue };
        let is_right = accounts::check(&name, &password);
        if let Some(account) = accounts::all().into_iter().find(|account| is_right && account.name == name) {
            break account;
        }
        sys::sleep_ms(1000);
        eprintln!("ad ya da parola yanlış");
    };
    let folder = if sys::change_folder(&account.home).is_ok() { account.home.as_str() } else { "/" };
    println!("Merhaba {}! Yerin {folder}, çıkmak için exit yaz.", account.name);
    if sys::set_user(account.id).is_ok() {
        accounts::run_shell(&[]);
    }
}
