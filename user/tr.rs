//! Replaces, deletes or squeezes characters: tr [-cds] SET [SET] FILE. A set is like a-z, [:upper:] or '\n'.
#![no_std]
#![no_main]

mod sys;

mod regex;

use sys::alloc::vec::Vec;
use sys::{Options, Out};

fn main(args: &str) {
    let mut options = Options::new(args, "cds", 1, "tr <eski> <yeni> <ad>, tr -d <silinecek> <ad>, tr -s <teke inecek> <ad>\n  -c ilk kümenin dışındakiler; küme: a-z [:upper:] '\\n'");
    // With a pipe, every name is a set.
    if sys::has_input() {
        options.names.push("-".into());
    }
    let is_deleting = options.has('d');
    let (sets, name) = match options.names.as_slice() {
        [sets @ .., name] if sets.len() <= 2 => (sets, name),
        _ => options.fail(),
    };
    // Without -d and -s there must be something to replace with; with -d a second set is for -s.
    let has_second = sets.len() == 2;
    if !has_second && !is_deleting && !options.has('s') || has_second && is_deleting && !options.has('s') {
        options.fail();
    }
    let (Some(from), Some(to)) = (expand(&sets[0]), expand(sets.get(1).map_or("", |set| set))) else { options.fail() };
    if has_second && to.is_empty() {
        options.fail();
    }
    let Ok(text) = str::from_utf8(sys::load(name)) else {
        return eprintln!("metin değil");
    };
    let is_outside = options.has('c');
    let mut out = Out::default();
    let mut previous = None;
    for c in text.chars() {
        // The place in the first set. A short second set repeats its last character.
        let place = match from.iter().rposition(|&other| other == c) {
            Some(_) if is_outside => None,
            None if is_outside => Some(usize::MAX),
            place => place,
        };
        let new = match place {
            Some(_) if is_deleting => continue,
            Some(place) if has_second && !is_deleting => to[place.min(to.len() - 1)],
            _ => c,
        };
        let is_squeezed = options.has('s') && if has_second { to.contains(&new) } else { place.is_some() };
        if is_squeezed && previous == Some(new) {
            continue;
        }
        previous = Some(new);
        out.put(new.encode_utf8(&mut [0; 4]).as_bytes());
    }
}

/// The characters of a set; None means a mistake.
fn expand(set: &str) -> Option<Vec<char>> {
    let mut chars = Vec::new();
    let mut rest = set;
    while let Some(first) = rest.chars().next() {
        if let Some(class) = rest.strip_prefix("[:") {
            let (name, after) = class.split_once(":]")?;
            regex::class(name)?.iter().for_each(|&(first, last)| chars.extend(first..=last));
            rest = after;
            continue;
        }
        let first = character(&mut rest).unwrap_or(first);
        let is_range = rest.starts_with('-') && rest.len() > 1;
        if is_range {
            rest = &rest[1..];
            let last = character(&mut rest)?;
            if last < first {
                return None;
            }
            chars.extend(first..=last);
        } else {
            chars.push(first);
        }
    }
    Some(chars)
}

/// Takes one character, which may be written with a backslash.
fn character(rest: &mut &str) -> Option<char> {
    let mut chars = rest.chars();
    let c = match chars.next()? {
        '\\' => match chars.next() {
            Some('n') => '\n',
            Some('t') => '\t',
            Some('r') => '\r',
            Some('s') => ' ',
            Some(c) => c,
            None => '\\',
        },
        c => c,
    };
    *rest = chars.as_str();
    Some(c)
}
