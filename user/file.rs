//! Tells what kind of data files hold: file [-b] NAME...
#![no_std]
#![no_main]

mod sys;

use sys::Options;

/// How files of a known kind start.
const STARTS: [(&[u8], &str); 14] = [
    (b"\x7fELF", "ELF programı"),
    (b"\x89PNG\r\n\x1a\n", "PNG resmi"),
    (b"\xff\xd8\xff", "JPEG resmi"),
    (b"GIF8", "GIF resmi"),
    (b"%PDF-", "PDF belgesi"),
    (b"PK\x03\x04", "ZIP arşivi"),
    (b"\x1f\x8b", "gzip ile sıkıştırılmış veri"),
    (b"BZh", "bzip2 ile sıkıştırılmış veri"),
    (b"\xfd7zXZ\0", "XZ ile sıkıştırılmış veri"),
    (b"\x28\xb5\x2f\xfd", "Zstandard ile sıkıştırılmış veri"),
    (b"\0asm", "WebAssembly programı"),
    (b"\xcf\xfa\xed\xfe", "Mach-O programı (macOS)"),
    (b"MZ", "Windows programı"),
    (b"SQLite format 3\0", "SQLite veritabanı"),
];

fn main(args: &str) {
    let options = Options::new(args, "b", 1, "file [-b adı yazmaz] <ad>...");
    for name in &options.names {
        let kind = if sys::is_folder(name) {
            "klasör"
        } else {
            match sys::try_load(name) {
                Some(data) => kind(data),
                None => continue,
            }
        };
        if options.has('b') {
            println!("{kind}");
        } else {
            println!("{name}: {kind}");
        }
    }
}

fn kind(data: &[u8]) -> &'static str {
    if data.is_empty() {
        return "boş";
    }
    if let Some((_, kind)) = STARTS.iter().find(|(start, _)| data.starts_with(start)) {
        // The byte at 18 is the kind of processor; 243 is RISC-V.
        return if data.starts_with(b"\x7fELF") && data.get(18) == Some(&243) { "ELF programı, RISC-V" } else { kind };
    }
    if data.starts_with(b"#!") {
        return "betik";
    }
    let is_text = |byte: &u8| !byte.is_ascii_control() || matches!(byte, b'\t' | b'\n' | b'\r' | 0x0c | 0x1b);
    if !data.iter().all(is_text) {
        return "veri";
    }
    match str::from_utf8(data) {
        Ok(text) if text.is_ascii() => "ASCII metin",
        Ok(_) => "UTF-8 metin",
        Err(_) => "veri",
    }
}
