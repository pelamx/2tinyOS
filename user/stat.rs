//! Shows what the disk knows about files: stat NAME...
#![no_std]
#![no_main]

mod sys;

use sys::Options;

fn main(args: &str) {
    let options = Options::new(args, "", 1, "stat <ad>...");
    for name in &options.names {
        if sys::is_folder(name) {
            let entries = sys::list(name).unwrap_or_default();
            let size: usize = entries.iter().map(|entry| entry.size).sum();
            println!("{name}: klasör, içinde {} öğe, toplam {size} bayt", entries.len());
        } else if let Some(data) = sys::try_load(name) {
            println!("{name}: dosya, {} bayt, diskte {} blok (4096 bayt)", data.len(), data.len().div_ceil(4096));
        }
    }
}
