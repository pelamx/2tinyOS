//! Sorts lines: sort [-nrufbsc] [-k FROM[,TO]] [-t X] [-o FILE] FILE...
#![no_std]
#![no_main]

mod sys;

use core::cmp::Ordering;
use sys::alloc::vec::Vec;
use sys::{Options, Out};

const USAGE: &str = "sort [-n sayıya göre] [-r ters] [-u yinelenenleri atar] [-f harf büyüklüğüne bakmaz]
  [-b baştaki boşlukları atlar] [-s eşitlerin sırasını korur] [-c yalnızca denetler]
  [-k <alan>[,<son alan>][nrf]] [-t <ayırıcı>] [-o <çıktı dosyası>] <ad>...";

/// How to compare two lines.
struct Order {
    /// The first and last field, counted from 1.
    fields: Option<(usize, usize)>,
    separator: Option<u8>,
    by_number: bool,
    ignore_case: bool,
    skip_blanks: bool,
    is_reversed: bool,
}

fn main(args: &str) {
    let options = Options::new(args, "<nrufbsck:t:o:", 1, USAGE);
    let mut order = Order {
        fields: None,
        separator: options.value('t').map(|text| match text.as_bytes() {
            [byte] => *byte,
            b"\\t" => b'\t',
            _ => options.fail(),
        }),
        by_number: options.has('n'),
        ignore_case: options.has('f'),
        skip_blanks: options.has('b'),
        is_reversed: options.has('r'),
    };
    if let Some(key) = options.value('k') {
        let end = key.trim_end_matches(['n', 'r', 'f', 'b']);
        let (from, to) = end.split_once(',').unwrap_or((end, ""));
        // The letters may also follow the first field.
        let from_end = from.trim_end_matches(['n', 'r', 'f', 'b']);
        let from = from_end.parse().ok().filter(|&from| from > 0);
        let to = if to.is_empty() { Some(usize::MAX) } else { to.parse().ok() };
        let (Some(from), Some(to)) = (from, to) else { options.fail() };
        order.fields = Some((from, to));
        order.by_number |= key.contains('n');
        order.is_reversed |= key.contains('r');
        order.ignore_case |= key.contains('f');
        order.skip_blanks |= key.contains('b');
    }

    let files: Vec<_> = options.files().collect();
    // Missing files must not lead to a shorter output file.
    if files.len() < options.names.len() && options.has('o') {
        return;
    }
    let mut lines: Vec<&[u8]> = files.iter().flat_map(|(_, data)| sys::lines(data)).collect();
    let is_stable = options.has('s') || options.has('u');
    let compare = |a: &&[u8], b: &&[u8]| {
        let mut result = order.compare(a, b);
        if !is_stable {
            result = result.then_with(|| a.cmp(b));
        }
        if order.is_reversed { result.reverse() } else { result }
    };
    if options.has('c') {
        let wrong = lines.windows(2).position(|pair| compare(&pair[0], &pair[1]) == Ordering::Greater);
        if let Some(i) = wrong {
            println!("sıralı değil: satır {}", i + 2);
        }
        return;
    }
    lines.sort_by(compare);
    if options.has('u') {
        lines.dedup_by(|b, a| order.compare(a, b) == Ordering::Equal);
    }
    match options.value('o') {
        Some(name) => {
            let mut result = Vec::new();
            for line in lines {
                result.extend_from_slice(line);
                result.push(b'\n');
            }
            if let Err(error) = sys::write_file(name, &result) {
                sys::complain(name, error);
            }
        }
        None => {
            let mut out = Out::default();
            lines.iter().for_each(|line| out.line(line));
        }
    }
}

impl Order {
    fn compare(&self, a: &[u8], b: &[u8]) -> Ordering {
        let (a, b) = (self.key(a), self.key(b));
        if self.by_number {
            return number(a).cmp(&number(b));
        }
        if self.ignore_case {
            return a.iter().map(u8::to_ascii_uppercase).cmp(b.iter().map(u8::to_ascii_uppercase));
        }
        a.cmp(b)
    }

    /// The part of the line that counts.
    fn key<'a>(&self, line: &'a [u8]) -> &'a [u8] {
        let Some((from, to)) = self.fields else {
            return if self.skip_blanks { line.trim_ascii_start() } else { line };
        };
        // The end of field number n. Without a separator, a field includes the blanks before it.
        let end = |start: usize| match self.separator {
            Some(separator) => line[start..].iter().position(|&byte| byte == separator).map(|len| start + len),
            None => {
                let blanks = line[start..].iter().take_while(|byte| byte.is_ascii_whitespace()).count();
                line[start + blanks..].iter().position(u8::is_ascii_whitespace).map(|len| start + blanks + len)
            }
        };
        let mut start = 0;
        for _ in 1..from {
            match end(start) {
                Some(end) => start = end + self.separator.is_some() as usize,
                None => return &[],
            }
        }
        let mut last = start;
        for i in from..=to {
            match end(last) {
                Some(end) if i == to => last = end,
                Some(end) => last = end + self.separator.is_some() as usize,
                None => {
                    last = line.len();
                    break;
                }
            }
        }
        let key = line.get(start..last).unwrap_or(&[]);
        if self.skip_blanks { key.trim_ascii_start() } else { key }
    }
}

/// The number a text starts with, times a billion, or 0. Later decimals do not count.
fn number(text: &[u8]) -> i128 {
    let text = text.trim_ascii_start();
    let (sign, text) = text.strip_prefix(b"-").map_or((1, text), |text| (-1, text));
    let is_digit = |byte: &&u8| byte.is_ascii_digit();
    let add = |value: i128, digit: &u8| value.saturating_mul(10).saturating_add((digit - b'0') as i128);
    let len = text.iter().take_while(is_digit).count();
    let whole = text[..len].iter().fold(0, add);
    let decimals = text[len..].strip_prefix(b".").unwrap_or(&[]).iter().take_while(is_digit);
    sign * decimals.chain([b'0'; 9].iter()).take(9).fold(whole, add)
}
