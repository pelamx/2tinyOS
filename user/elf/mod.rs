//! Reads how ELF files are built.
#![allow(dead_code)]

use crate::sys::alloc::{string::String, vec::Vec};

/// The number for RISC-V at place 18.
pub const RISC_V: usize = 243;
/// The flag of sections with code.
pub const CODE: usize = 4;
/// The kind of sections that take no place in the file.
pub const EMPTY: usize = 8;

pub struct Section {
    pub name: String,
    pub kind: usize,
    pub flags: usize,
    pub start: usize,
    pub offset: usize,
    pub size: usize,
}

/// Says why it is not a file that the functions here can read.
pub fn check(data: &[u8]) -> Result<(), &'static str> {
    if !data.starts_with(b"\x7fELF") {
        return Err("ELF dosyası değil");
    }
    // 64 bits, and the lowest byte of a number first.
    if data.get(4..6) == Some(&[2, 1]) { Ok(()) } else { Err("yalnızca 64 bit, little-endian dosyalar okunur") }
}

pub fn number(data: &[u8], at: usize, size: usize) -> Option<usize> {
    let bytes = data.get(at..at.checked_add(size)?)?;
    Some(bytes.iter().rev().fold(0, |number, &byte| number << 8 | byte as usize))
}

/// None if the file points to something outside of it.
pub fn sections(data: &[u8]) -> Option<Vec<Section>> {
    let (start, size, count) = (number(data, 40, 8)?, number(data, 58, 2)?, number(data, 60, 2)?);
    // One of the sections has the names of all.
    let names = number(data, 62, 2)?;
    let field = |i: usize, place, len| number(data, start.checked_add(i * size)?.checked_add(place)?, len);
    let section = |i| {
        let name = data.get(field(names, 24, 8)?.checked_add(field(i, 0, 4)?)?..)?.split(|&byte| byte == 0).next()?;
        Some(Section {
            name: String::from_utf8_lossy(name).into(),
            kind: field(i, 4, 4)?,
            flags: field(i, 8, 8)?,
            start: field(i, 16, 8)?,
            offset: field(i, 24, 8)?,
            size: field(i, 32, 8)?,
        })
    };
    (0..count).map(section).collect()
}
