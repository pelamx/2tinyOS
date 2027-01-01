//! Shows how a program file is built: readelf [-hlS] FILE...
#![no_std]
#![no_main]

mod elf;
mod sys;

use core::fmt::Write;
use elf::number;
use sys::Options;
use sys::alloc::string::String;

fn main(args: &str) {
    let options = Options::new(args, "hlS", 1, "readelf [-h başlık] [-l belleğe yüklenen parçalar] [-S bölümler] <ad>...");
    for (name, data) in options.files() {
        if options.names.len() > 1 {
            println!("{name}:");
        }
        if let Err(error) = elf::check(data) {
            eprintln!("{name}: {error}");
            continue;
        }
        let shows = |letter| options.has(letter) || !"hlS".chars().any(|letter| options.has(letter));
        match describe(data, shows) {
            Some(text) => print!("{text}"),
            None => {
                eprintln!("{name}: dosya bozuk ya da eksik");
            }
        }
    }
}

/// None if the file points to something outside of it.
fn describe(data: &[u8], shows: impl Fn(char) -> bool) -> Option<String> {
    let mut out = String::new();
    let (segments, segment_size, segment_count) = (number(data, 32, 8)?, number(data, 54, 2)?, number(data, 56, 2)?);
    let sections = elf::sections(data)?;
    if shows('h') {
        let kind = match number(data, 16, 2)? {
            1 => "derleyici çıktısı (REL)",
            2 => "program (EXEC)",
            3 => "yeri değişebilen program ya da kitaplık (DYN)",
            4 => "bellek dökümü (CORE)",
            _ => "bilinmiyor",
        };
        let machine = match number(data, 18, 2)? {
            62 => "x86-64",
            183 => "ARM64",
            elf::RISC_V => "RISC-V",
            _ => "bilinmiyor",
        };
        writeln!(out, "tür        {kind}\nişlemci    {machine}, 64 bit\nbaşlangıç  {:#x}", number(data, 24, 8)?).ok()?;
        writeln!(out, "parça      {segment_count}\nbölüm      {}", sections.len()).ok()?;
    }
    if shows('l') {
        writeln!(out, "\nparça    dosyadaki yer  adres         dosyada   bellekte  izin").ok()?;
        for i in 0..segment_count {
            let at = segments.checked_add(i * segment_size)?;
            let field = |place, size| number(data, at.checked_add(place)?, size);
            let kind = match field(0, 4)? {
                1 => "LOAD",
                2 => "DYNAMIC",
                3 => "INTERP",
                4 => "NOTE",
                6 => "PHDR",
                7 => "TLS",
                0x6474_e551 => "STACK",
                0x6474_e552 => "RELRO",
                _ => "?",
            };
            let flags = field(4, 4)?;
            let flag = |bit, letter| if flags & bit != 0 { letter } else { '-' };
            writeln!(
                out,
                "{kind:8} {:<#14x} {:<#13x} {:<#9x} {:<#9x} {}{}{}",
                field(8, 8)?, field(16, 8)?, field(32, 8)?, field(40, 8)?, flag(4, 'r'), flag(2, 'w'), flag(1, 'x')
            )
            .ok()?;
        }
    }
    if shows('S') {
        writeln!(out, "\nbölüm              adres         dosyadaki yer  boyut").ok()?;
        for section in sections {
            let elf::Section { name, start, offset, size, .. } = section;
            writeln!(out, "{name:18} {start:<#13x} {offset:<#14x} {size:#x}").ok()?;
        }
    }
    Some(out)
}
