//! Compares two sorted files: comm [-123] FILE FILE. The columns are: only in the first, only in the second, in both.
#![no_std]
#![no_main]

mod sys;

use core::cmp::Ordering;
use sys::{Options, Out};

fn main(args: &str) {
    // Options::new takes -12 for a name, because it looks like a number.
    let mut hidden = [false; 3];
    let mut options = Options::new(args, "", 2, "comm [-1] [-2] [-3 bu sütunu gizler] <ad> <ad>");
    options.names.retain(|name| {
        let digits = name.strip_prefix('-').filter(|digits| digits.bytes().all(|digit| (b'1'..=b'3').contains(&digit)));
        digits.into_iter().flat_map(str::bytes).for_each(|digit| hidden[(digit - b'1') as usize] = true);
        digits.is_none()
    });
    let [a, b] = options.names.as_slice() else { options.fail() };
    let (mut a, mut b) = (sys::lines(sys::load(a)).peekable(), sys::lines(sys::load(b)).peekable());
    let mut out = Out::default();
    loop {
        let order = match (a.peek(), b.peek()) {
            (Some(a), Some(b)) => a.cmp(b),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => return,
        };
        let from_a = if order != Ordering::Greater { a.next() } else { None };
        let from_b = if order != Ordering::Less { b.next() } else { None };
        let column = match order {
            Ordering::Less => 0,
            Ordering::Greater => 1,
            Ordering::Equal => 2,
        };
        if !hidden[column] {
            hidden[..column].iter().filter(|&&hidden| !hidden).for_each(|_| out.put(b"\t"));
            out.line(from_a.or(from_b).unwrap_or(&[]));
        }
    }
}
