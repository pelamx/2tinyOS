//! Shows how a program file is built: readelf [-hlS] FILE...
#![no_std]
#![no_main]

mod sys;

use core::fmt::Write;
use sys::Options;
use sys::alloc::string::String;

fn main(args: &str) {
    let options = Options::new(args, "hlS", 1, "readelf [-h başlık] [-l belleğe yüklenen parçalar] [-S bölümler] <ad>...");
    for (name, data) in options.files() {
        if options.names.len() > 1 {
            println!("{name}:");
        }
        if !data.starts_with(b"\x7fELF") {
            eprintln!("{name}: ELF dosyası değil");
            sys::set_status(1);
            continue;
        }
        // 64 bits, and the lowest byte of a number first.
        if data.get(4..6) != Some(&[2, 1]) {
            eprintln!("{name}: yalnızca 64 bit, little-endian dosyalar okunur");
            sys::set_status(1);
            continue;
        }
        let shows = |letter| options.has(letter) || !"hlS".chars().any(|letter| options.has(letter));
        match describe(data, shows) {
            Some(text) => print!("{text}"),
            None => {
                eprintln!("{name}: dosya bozuk ya da eksik");
                sys::set_status(1);
            }
        }
    }
}

/// None if the file points to something outside of it.
fn describe(data: &[u8], shows: impl Fn(char) -> bool) -> Option<String> {
    let mut out = String::new();
    let (segments, segment_size, segment_count) = (number(data, 32, 8)?, number(data, 54, 2)?, number(data, 56, 2)?);
    let (sections, section_size, section_count) = (number(data, 40, 8)?, number(data, 58, 2)?, number(data, 60, 2)?);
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
            243 => "RISC-V",
            _ => "bilinmiyor",
        };
        writeln!(out, "tür        {kind}\nişlemci    {machine}, 64 bit\nbaşlangıç  {:#x}", number(data, 24, 8)?).ok()?;
        writeln!(out, "parça      {segment_count}\nbölüm      {section_count}").ok()?;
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
        // One of the sections has the names of all.
        let names = number(data, 62, 2)?;
        for i in 0..section_count {
            let field = |i: usize, place, size| {
                number(data, sections.checked_add(i * section_size)?.checked_add(place)?, size)
            };
            let start = field(names, 24, 8)?.checked_add(field(i, 0, 4)?)?;
            let name = data.get(start..)?.split(|&byte| byte == 0).next()?;
            let name = String::from_utf8_lossy(name);
            writeln!(out, "{name:18} {:<#13x} {:<#14x} {:#x}", field(i, 16, 8)?, field(i, 24, 8)?, field(i, 32, 8)?).ok()?;
        }
    }
    Some(out)
}

fn number(data: &[u8], at: usize, size: usize) -> Option<usize> {
    let bytes = data.get(at..at.checked_add(size)?)?;
    Some(bytes.iter().rev().fold(0, |number, &byte| number << 8 | byte as usize))
}
