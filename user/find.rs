//! Finds files in folders: find [FOLDER...] [-name PATTERN] [-iname PATTERN] [-type f|d] [-maxdepth N] [-size [+-]N[ckM]] [-mtime [+-]DAYS] [-newer FILE]
#![no_std]
#![no_main]

mod sys;

mod regex;

use regex::{Kind, Regex};
use sys::alloc::string::String;
use sys::alloc::vec::Vec;
use sys::{Entry, Out};

const USAGE: &str = "find [klasör...] [-name <desen>] [-iname <desen>] [-type f|d] [-maxdepth <n>] [-size [+-]<n>[ckM]] [-mtime [+-]<gün>] [-newer <dosya>]";

fn main(args: &str) {
    if run(args).is_none() {
        eprintln!("kullanım: {USAGE}");
    }
}

/// None means wrong arguments.
fn run(args: &str) -> Option<()> {
    let mut folders = Vec::new();
    let mut patterns = Vec::new();
    let (mut kind, mut depth, mut sizes) = (None, usize::MAX, 0..=usize::MAX);
    let (mut days, mut newer) = (0..=usize::MAX, None);
    let now = sys::time().unwrap_or(0);
    let mut words = sys::words(args).into_iter();
    while let Some(word) = words.next() {
        match word.as_str() {
            "-name" | "-iname" => patterns.push(glob(&words.next()?, word == "-iname")?),
            "-type" => kind = Some(words.next().filter(|kind| kind == "f" || kind == "d")? == "d"),
            "-maxdepth" => depth = words.next()?.parse().ok()?,
            "-size" => {
                let size = words.next()?;
                let digits = size.trim_start_matches(['+', '-']);
                let number = digits.trim_end_matches(['c', 'k', 'M']);
                let unit = match &digits[number.len()..] {
                    "c" | "" => 1,
                    "k" => 1 << 10,
                    "M" => 1 << 20,
                    _ => return None,
                };
                let number = number.parse::<usize>().ok()?.checked_mul(unit)?;
                sizes = range(&size, number)?;
            }
            "-mtime" => {
                let word = words.next()?;
                days = range(&word, word.trim_start_matches(['+', '-']).parse().ok()?)?;
            }
            "-newer" => {
                let name = words.next()?;
                let Some(entry) = sys::entry(&name) else {
                    sys::complain(&name, sys::fs::Error::NotFound);
                    return Some(());
                };
                newer = Some(entry.time);
            }
            option if option.starts_with('-') => return None,
            _ => folders.push(word),
        }
    }
    if folders.is_empty() {
        folders.push(".".into());
    }
    let mut out = Out::default();
    for folder in folders {
        let Some(entry) = sys::entry(&folder) else {
            sys::complain(&folder, sys::fs::Error::NotFound);
            continue;
        };
        let is_folder = entry.name.ends_with('/');
        let mut entries = Vec::from([Entry { name: if is_folder { "/".into() } else { String::new() }, ..entry }]);
        if is_folder {
            entries.extend(sys::list(&folder).unwrap_or_default());
        }
        for Entry { name, size, time, .. } in entries {
            let is_dir = name.ends_with('/');
            let name = name.trim_end_matches('/');
            let path = if name.is_empty() { folder.clone() } else { sys::join(&folder, name) };
            let last = if name.is_empty() { sys::split_path(&folder).1 } else { sys::split_path(name).1 };
            let own_depth = if name.is_empty() { 0 } else { name.split('/').count() };
            if own_depth <= depth
                && kind.is_none_or(|kind| kind == is_dir)
                && sizes.contains(&size)
                && days.contains(&(now.saturating_sub(time) / 86_400))
                && newer.is_none_or(|newer| time > newer)
                && patterns.iter_mut().all(|pattern| pattern.find(last.as_bytes(), 0).is_some())
            {
                out.line(path.as_bytes());
            }
        }
    }
    Some(())
}

/// The numbers that +N, -N or N mean.
fn range(word: &str, number: usize) -> Option<core::ops::RangeInclusive<usize>> {
    Some(match word.as_bytes().first()? {
        b'+' => number.checked_add(1)?..=usize::MAX,
        b'-' => 0..=number.checked_sub(1)?,
        _ => number..=number,
    })
}

/// Turns a pattern with * ? and [] into a regular expression.
fn glob(pattern: &str, ignore_case: bool) -> Option<Regex> {
    let mut text = String::new();
    let mut in_set = false;
    for c in pattern.chars() {
        match c {
            '[' if !in_set => in_set = true,
            ']' => in_set = false,
            '!' if text.ends_with('[') => {
                text.push('^');
                continue;
            }
            '*' if !in_set => text.push('.'),
            '?' if !in_set => {
                text.push('.');
                continue;
            }
            '.' | '^' | '$' | '\\' if !in_set => text.push('\\'),
            _ => {}
        }
        text.push(c);
    }
    let mut regex = Regex::new(&text, Kind::Basic, ignore_case)?;
    regex.whole_line();
    Some(regex)
}
