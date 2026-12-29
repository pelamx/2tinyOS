//! Shows the bytes of a file as numbers: od [-A d|o|x|n] [-t o1|x1|u1|c] [-j START] [-N LENGTH] FILE
#![no_std]
#![no_main]

mod sys;

use core::fmt::Write;
use sys::{Options, Out};

fn main(args: &str) {
    let options = Options::new(args, "<A:t:j:N:cbx", 1, "od [-A d|o|x|n adres] [-t o1|x1|u1|c] [-c] [-j <başlangıç>] [-N <uzunluk>] <ad>");
    let kind = if options.has('c') { "c" } else { options.value('t').unwrap_or(if options.has('x') { "x1" } else { "o1" }) };
    let address = options.value('A').unwrap_or("o");
    if !matches!(kind, "o1" | "x1" | "u1" | "c") || !matches!(address, "d" | "o" | "x" | "n") {
        options.fail();
    }
    let data = sys::load(&options.names[0]);
    let start = options.number('j').unwrap_or(0).min(data.len());
    let end = start + options.number('N').unwrap_or(usize::MAX).min(data.len() - start);
    let mut out = Out::default();
    let show_address = |out: &mut Out, at: usize| {
        let _ = match address {
            "d" => write!(out, "{at:07}"),
            "o" => write!(out, "{at:07o}"),
            "x" => write!(out, "{at:07x}"),
            _ => Ok(()),
        };
    };
    for (i, line) in data[start..end].chunks(16).enumerate() {
        show_address(&mut out, start + i * 16);
        for &byte in line {
            let _ = match (kind, byte) {
                ("x1", _) => write!(out, " {byte:02x}"),
                ("u1", _) => write!(out, " {byte:3}"),
                ("c", 0) => write!(out, "  \\0"),
                ("c", b'\n') => write!(out, "  \\n"),
                ("c", b'\t') => write!(out, "  \\t"),
                ("c", b'\r') => write!(out, "  \\r"),
                ("c", b' '..0x7f) => write!(out, "   {}", byte as char),
                _ => write!(out, " {byte:03o}"),
            };
        }
        out.put(b"\n");
    }
    if address != "n" {
        show_address(&mut out, end);
        out.put(b"\n");
    }
}
