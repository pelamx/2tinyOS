//! Shows what the disk knows about files: stat NAME...
#![no_std]
#![no_main]

mod accounts;
mod calendar;
mod sha256;
mod sys;

use sys::{Options, Out};

fn main(args: &str) {
    let options = Options::new(args, "", 1, "stat <ad>...");
    for name in &options.names {
        let Some(entry) = sys::entry(name) else {
            sys::complain(name, sys::fs::Error::NotFound);
            continue;
        };
        if entry.name.ends_with('/') {
            let entries = sys::list(name).unwrap_or_default();
            let size: usize = entries.iter().map(|entry| entry.size).sum();
            println!("{name}: klasör, içinde {} öğe, toplam {size} bayt", entries.len());
        } else {
            println!("{name}: dosya, {} bayt, diskte {} blok (4096 bayt)", entry.size, entry.size.div_ceil(4096));
        }
        let rights = entry.rights;
        let owner = accounts::name_of(&accounts::all(), rights.owner);
        println!("  sahibi: {owner}, izinler: {:03o} ({})", rights.mode, sys::mode_text(rights.mode));
        // The root has no time.
        if entry.time > 0 {
            let mut out = Out::default();
            calendar::show("  son değişiklik: %e %B %Y %A %T\n", entry.time as i64, &mut out);
        }
    }
}
