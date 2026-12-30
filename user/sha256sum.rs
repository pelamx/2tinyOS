//! Prints or checks SHA-256 checksums: sha256sum FILE..., sha256sum -c LIST
#![no_std]
#![no_main]

mod sha256;
mod sys;

use sys::Options;
use sys::alloc::string::String;

fn main(args: &str) {
    let options = Options::new(args, "<c", 1, "sha256sum [-c listedekileri denetler] <ad>...");
    for (name, data) in options.files() {
        if !options.has('c') {
            println!("{}  {name}", checksum(data));
            continue;
        }
        for line in str::from_utf8(data).unwrap_or("").lines() {
            let Some((wanted, name)) = line.split_once(' ') else {
                eprintln!("satır anlaşılmadı: {line}");
                continue;
            };
            let name = name.trim_start_matches([' ', '*']);
            if let Some(data) = sys::try_load(name) {
                println!("{name}: {}", if checksum(data) == wanted.to_ascii_lowercase() { "TAMAM" } else { "HATALI" });
            }
        }
    }
}

fn checksum(data: &[u8]) -> String {
    sha256::digest(data).iter().map(|byte| sys::alloc::format!("{byte:02x}")).collect()
}
