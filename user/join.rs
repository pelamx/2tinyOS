//! Joins the lines of two sorted files that have the same first field: join [-t X] FILE FILE
#![no_std]
#![no_main]

mod sys;

use core::cmp::Ordering;
use sys::alloc::vec::Vec;
use sys::{Options, Out};

fn main(args: &str) {
    let options = Options::new(args, "t:", 2, "join [-t <ayırıcı>] <ad> <ad>");
    let [a, b] = options.names.as_slice() else { options.fail() };
    let separator = match options.value('t').map(str::as_bytes) {
        None => None,
        Some(&[byte]) => Some(byte),
        _ => options.fail(),
    };
    let split = |line: &'static [u8]| -> Vec<&'static [u8]> {
        match separator {
            Some(separator) => line.split(|&byte| byte == separator).collect(),
            None => line.split(u8::is_ascii_whitespace).filter(|field| !field.is_empty()).collect(),
        }
    };
    let read = |name: &str| -> Vec<Vec<&[u8]>> {
        sys::lines(sys::load(name)).map(split).filter(|fields| !fields.is_empty()).collect()
    };
    let (a, b) = (read(a), read(b));
    let mut out = Out::default();
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        match a[i][0].cmp(b[j][0]) {
            Ordering::Less => i += 1,
            Ordering::Greater => j += 1,
            Ordering::Equal => {
                // Every line with this field goes with every such line of the other file.
                for other in b[j..].iter().take_while(|other| other[0] == a[i][0]) {
                    for (n, field) in a[i].iter().chain(&other[1..]).enumerate() {
                        if n > 0 {
                            out.put(&[separator.unwrap_or(b' ')]);
                        }
                        out.put(field);
                    }
                    out.put(b"\n");
                }
                i += 1;
            }
        }
    }
}
