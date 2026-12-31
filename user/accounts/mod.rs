//! Users and their passwords. Not every program uses everything here.
//!
//! /etc/users has a line name:number:folder for each user and can be read by everybody. /etc/passwords has
//! name:rounds:salt:digest and can be read only by user 0, called root.
#![allow(dead_code)]

use crate::eprintln;
use crate::sha256;
use crate::sys::alloc::{format, string::String, vec::Vec};
use crate::sys::{self, fs::Error};

pub const USERS: &str = "/etc/users";
const PASSWORDS: &str = "/etc/passwords";
/// How long it takes to check a password. Files keep their own number, so this can grow.
const ROUNDS: usize = 600_000;

pub struct Account {
    pub name: String,
    pub id: u32,
    pub home: String,
}

/// The file's text, empty if there is none. Any other error ends the program: whoever took the file for
/// empty would then save it without the other users.
fn read(name: &str) -> String {
    match sys::read_vec(name) {
        Ok(text) => String::from_utf8_lossy(&text).into(),
        Err(Error::NotFound) => String::new(),
        Err(error) => {
            sys::complain(name, error);
            sys::exit()
        }
    }
}

/// All users; at least root.
pub fn all() -> Vec<Account> {
    let accounts = read(USERS).lines().filter_map(|line| {
        let mut fields = line.split(':');
        let (name, id, home) = (fields.next()?, fields.next()?, fields.next()?);
        Some(Account { name: name.into(), id: id.parse().ok()?, home: home.into() })
    }).collect::<Vec<_>>();
    if accounts.is_empty() { Vec::from([Account { name: "root".into(), id: 0, home: "/".into() }]) } else { accounts }
}

/// A user's name, or the number if there is no such user any more.
pub fn name_of(accounts: &[Account], id: u32) -> String {
    accounts.iter().find(|account| account.id == id).map_or_else(|| format!("{id}"), |account| account.name.clone())
}

pub fn save(accounts: &[Account]) -> Result<(), Error> {
    let lines: String = accounts.iter().map(|user| format!("{}:{}:{}\n", user.name, user.id, user.home)).collect();
    sys::write_file(USERS, lines.as_bytes())
}

pub fn has_password(name: &str) -> bool {
    read(PASSWORDS).lines().any(|line| line.split(':').next() == Some(name))
}

/// Whether this is the user's password. One that was stored with fewer rounds is stored again.
pub fn check(name: &str, password: &str) -> bool {
    let text = read(PASSWORDS);
    // For an unknown user it does the same work, so the time does not tell which names exist.
    let line = text.lines().find(|line| line.split(':').next() == Some(name)).unwrap_or("::");
    let mut fields = line.split(':').skip(1);
    let mut next = || fields.next().unwrap_or("");
    let (rounds, salt, digest) = (next().parse().unwrap_or(ROUNDS), next(), next());
    let is_right = hex(&sha256::stretch(password.as_bytes(), salt.as_bytes(), rounds)) == digest;
    if is_right && rounds < ROUNDS {
        // Without it the old one still works.
        let _ = set_password(name, Some(password));
    }
    is_right
}

/// Stores a new password, or with None removes the old one.
// shortcut: two changes at the same moment can lose one of them; needs a lock when many people log in
pub fn set_password(name: &str, password: Option<&str>) -> Result<(), Error> {
    let mut new = String::new();
    if let Some(password) = password {
        let mut salt = [0; 16];
        sys::random(&mut salt)?;
        let salt = hex(&salt);
        let digest = hex(&sha256::stretch(password.as_bytes(), salt.as_bytes(), ROUNDS));
        new = format!("{name}:{ROUNDS}:{salt}:{digest}\n");
    }
    // Only now, because the digest takes long and others may change the file meanwhile.
    let old = read(PASSWORDS);
    let mut text: String =
        old.lines().filter(|line| line.split(':').next() != Some(name)).map(|line| format!("{line}\n")).collect();
    text += &new;
    if !sys::exists(PASSWORDS) {
        // It must be closed to others before anything is in it.
        sys::write_file(PASSWORDS, &[])?;
        sys::set_rights(PASSWORDS, None, Some(0o600))?;
    }
    sys::write_file(PASSWORDS, text.as_bytes())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Reads a line from the keyboard, even if there is a pipe. None after Ctrl-C or without a keyboard.
pub fn ask(question: &str, is_secret: bool) -> Option<String> {
    let show = |text: &[u8]| {
        let _ = sys::write_screen(text);
    };
    show(question.as_bytes());
    let mut line = Vec::new();
    loop {
        match sys::read_key()? {
            b'\r' | b'\n' => {
                show(b"\n");
                return String::from_utf8(line).ok();
            }
            3 => {
                show(b"^C\n");
                return None;
            }
            8 | 0x7f => {
                // A letter may take several bytes.
                while line.pop().is_some_and(|byte| byte & 0xc0 == 0x80) {}
                if !is_secret {
                    show(b"\r\x1b[K");
                    show(question.as_bytes());
                    show(&line);
                }
            }
            key if key >= b' ' => {
                line.push(key);
                if !is_secret {
                    show(&[key]);
                }
            }
            _ => {}
        }
    }
}

/// Asks twice for a new password; None after a message.
pub fn ask_new(name: &str) -> Option<String> {
    let password = ask(&format!("{name} için yeni parola (yazarken görünmez): "), true)?;
    if password.is_empty() {
        eprintln!("parola boş olamaz");
        return None;
    }
    if ask("parola bir daha: ", true)? != password {
        eprintln!("iki parola aynı değil");
        return None;
    }
    Some(password)
}

/// Runs a shell with these words after its name and ends this program with its status.
pub fn run_shell(words: &[String]) {
    let words = [&["/bin/sh".into()], words].concat();
    match sys::spawn(&words, sys::INPUT, sys::OUTPUT, 0) {
        Ok(id) => {
            sys::set_foreground(id);
            sys::set_status(sys::wait(id));
        }
        Err(error) => sys::complain("/bin/sh", error),
    }
}
