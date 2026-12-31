//! Prints parts of every line: cut -f LIST [-d X] [-s] FILE..., cut -c LIST FILE..., cut -b LIST FILE...
#![no_std]
#![no_main]

mod sys;

use sys::alloc::vec::Vec;
use sys::{Options, Out};

fn main(args: &str) {
    let options = Options::new(args, "<f:c:b:d:s", 1, "cut -f <liste> [-d <ayırıcı>] [-s ayırıcısız satırları atlar] <ad>...\n  ya da -c <liste> karakterler, -b <liste> baytlar; liste: 1,3 2-4 3- -2");
    let Some(kind) = ['f', 'c', 'b'].into_iter().find(|&kind| options.has(kind)) else { options.fail() };
    let list: Option<Vec<(usize, usize)>> = options.value(kind).unwrap_or("").split(',').map(range).collect();
    let Some(list) = list else { options.fail() };
    let is_chosen = |i: usize| list.iter().any(|&(first, last)| (first..=last).contains(&(i + 1)));
    let separator = match options.value('d') {
        None | Some("\\t") => b"\t",
        Some(text) if text.chars().count() == 1 => text.as_bytes(),
        _ => options.fail(),
    };
    let mut out = Out::default();
    let mut cut = |out: &mut Out, line: &[u8]| {
        let mut result = Vec::new();
        if kind == 'f' {
            let parts = Parts { rest: Some(line), separator };
            let count = Parts { rest: Some(line), separator }.count();
            if count == 1 {
                if !options.has('s') {
                    out.line(line);
                }
                return true;
            }
            for (n, (_, part)) in parts.enumerate().filter(|&(i, _)| is_chosen(i)).enumerate() {
                if n > 0 {
                    result.extend_from_slice(separator);
                }
                result.extend_from_slice(part);
            }
        } else {
            // A character starts at every byte that does not continue one.
            let mut i = 0;
            for (at, &byte) in line.iter().enumerate() {
                i += (at > 0 && (kind == 'b' || byte & 0xc0 != 0x80)) as usize;
                if is_chosen(i) {
                    result.push(byte);
                }
            }
        }
        out.line(&result);
        true
    };
    for name in &options.names {
        sys::each_line(name, &mut out, &mut cut);
    }
}

/// Reads 3, 2-4, 3- or -2.
fn range(text: &str) -> Option<(usize, usize)> {
    let (first, last) = text.split_once('-').unwrap_or((text, text));
    let number = |text: &str, missing| if text.is_empty() { Some(missing) } else { text.parse().ok() };
    (!text.is_empty() && text != "-").then_some(())?;
    Some((number(first, 1).filter(|&first| first > 0)?, number(last, usize::MAX)?))
}

struct Parts<'a> {
    rest: Option<&'a [u8]>,
    separator: &'a [u8],
}

impl<'a> Iterator for Parts<'a> {
    type Item = &'a [u8];

    fn next(&mut self) -> Option<&'a [u8]> {
        let rest = self.rest?;
        let end = rest.windows(self.separator.len()).position(|part| part == self.separator);
        self.rest = end.map(|end| &rest[end + self.separator.len()..]);
        Some(&rest[..end.unwrap_or(rest.len())])
    }
}
