//! Shows the instructions of a RISC-V program: objdump [-d] FILE...
#![no_std]
#![no_main]

mod elf;
mod riscv;
mod sys;

use core::fmt::Write;
use sys::{Options, Out};

fn main(args: &str) {
    let options = Options::new(args, "d", 1, "objdump [-d] <ad>...\n  programın RISC-V komutlarını yazar: adres, baytlar, komut; # işaretinden sonra ulaşılan adres");
    let mut out = Out::default();
    for (name, data) in options.files() {
        let code = elf::check(data).and_then(|()| {
            if elf::number(data, 18, 2) != Some(elf::RISC_V) {
                return Err("RISC-V programı değil");
            }
            elf::sections(data).ok_or("dosya bozuk ya da eksik")
        });
        let sections = match code {
            Ok(sections) => sections,
            Err(error) => {
                eprintln!("{name}: {error}");
                continue;
            }
        };
        if options.names.len() > 1 {
            let _ = writeln!(out, "{name}:");
        }
        for section in sections.iter().filter(|section| section.flags & elf::CODE != 0 && section.kind != elf::EMPTY) {
            let end = section.offset.checked_add(section.size);
            let Some(code) = end.and_then(|end| data.get(section.offset..end)) else {
                eprintln!("{name}: dosya bozuk ya da eksik");
                break;
            };
            let _ = writeln!(out, "{}:", section.name);
            show(&mut out, code, section.start);
        }
    }
}

fn show(out: &mut Out, code: &[u8], start: usize) {
    // What auipc has put into the registers. With the number in a later instruction it makes an address.
    let mut known: [Option<usize>; 32] = [None; 32];
    let mut i = 0;
    while i < code.len() {
        let at = start.wrapping_add(i);
        // The lowest two bits are set in instructions of 32 bits.
        let size = if code[i] & 3 == 3 { 4 } else { 2 };
        let Some(raw) = elf::number(code, i, size) else {
            let _ = writeln!(out, "{at:x}: {:02x?}", &code[i..]);
            return;
        };
        i += size;
        let word = if size == 4 { Some(raw as u32) } else { riscv::expand(raw as u16) };
        let text = word.and_then(|word| Some((word, riscv::describe(word, at)?)));
        let _ = write!(out, "{at:x}: {raw:0digits$x}{:1$}", "", 10 - size * 2, digits = size * 2);
        let Some((word, text)) = text else {
            // All zeros is what compilers put where nothing may ever arrive.
            out.line(if raw == 0 { b"unimp" } else { b"?" });
            continue;
        };
        let _ = write!(out, "{text}");
        let parts = riscv::parts(word);
        let address = known[parts.first].map(|address| address.wrapping_add(parts.number as usize));
        let is_add = parts.code == riscv::ADDI && word >> 12 & 7 == 0;
        if let Some(address) = address
            && (is_add || matches!(parts.code, riscv::LOAD | riscv::STORE | riscv::JUMP_TO))
        {
            let _ = write!(out, "  # {address:#x}");
        }
        out.put(b"\n");
        match parts.code {
            // Other instructions may jump to what follows, with other values in the registers.
            riscv::JUMP | riscv::JUMP_TO | riscv::BRANCH => known = [None; 32],
            riscv::STORE => {}
            riscv::AUIPC => known[parts.to] = Some(at.wrapping_add((word & !0xfff) as i32 as usize)),
            _ => known[parts.to] = None,
        }
    }
}
