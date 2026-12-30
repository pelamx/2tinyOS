//! Shows how two files differ: diff [-uqiw] OLD NEW
#![no_std]
#![no_main]

mod sys;

use core::fmt::Write;
use sys::alloc::vec;
use sys::alloc::vec::Vec;
use sys::{Options, Out};

/// Lines old[old_start..old_end] became new[new_start..new_end].
#[derive(Clone, Copy)]
struct Change {
    old_start: usize,
    old_end: usize,
    new_start: usize,
    new_end: usize,
}

/// How many equal lines -u shows around changes.
const AROUND: usize = 3;

fn main(args: &str) {
    let options = Options::new(args, "uqiw", 2, "diff [-u birleşik biçim] [-q yalnızca farklı mı] [-i harf büyüklüğüne bakmaz] [-w boşluklara bakmaz] <eski> <yeni>");
    let [old_name, new_name] = options.names.as_slice() else { options.fail() };
    let (old_data, new_data) = (sys::load(old_name), sys::load(new_name));
    // What is compared, which with -i and -w is not the line itself.
    let simplify = |line: &[u8]| {
        let mut line = Vec::from(line);
        if options.has('w') {
            line.retain(|byte| !byte.is_ascii_whitespace());
        }
        if options.has('i') {
            line.make_ascii_lowercase();
        }
        line
    };
    let old: Vec<&[u8]> = sys::lines(old_data).collect();
    let new: Vec<&[u8]> = sys::lines(new_data).collect();
    let old_keys: Vec<_> = old.iter().map(|line| simplify(line)).collect();
    let new_keys: Vec<_> = new.iter().map(|line| simplify(line)).collect();
    let changes = compare(&old_keys, &new_keys);
    if changes.is_empty() {
        return;
    }
    sys::set_status(1);
    let is_binary = old_data.contains(&0) || new_data.contains(&0);
    if options.has('q') || is_binary {
        return println!("{old_name} ve {new_name} farklı");
    }
    let mut out = Out::default();
    if options.has('u') {
        return unified(&old, &new, &changes, old_name, new_name, &mut out);
    }
    for change in changes {
        let (removed, added) = (&old[change.old_start..change.old_end], &new[change.new_start..change.new_end]);
        range(&mut out, change.old_start, removed.len());
        out.put(if removed.is_empty() { b"a" } else if added.is_empty() { b"d" } else { b"c" });
        range(&mut out, change.new_start, added.len());
        out.put(b"\n");
        mark(&mut out, b"< ", removed);
        if !removed.is_empty() && !added.is_empty() {
            out.line(b"---");
        }
        mark(&mut out, b"> ", added);
    }
}

fn mark(out: &mut Out, mark: &[u8], lines: &[&[u8]]) {
    for line in lines {
        out.put(mark);
        out.line(line);
    }
}

/// Writes 3 or 3,5, or the line before if there are none.
fn range(out: &mut Out, start: usize, len: usize) {
    let _ = if len > 1 { write!(out, "{},{}", start + 1, start + len) } else { write!(out, "{}", start + len) };
}

fn unified(old: &[&[u8]], new: &[&[u8]], changes: &[Change], old_name: &str, new_name: &str, out: &mut Out) {
    let _ = writeln!(out, "--- {old_name}\n+++ {new_name}");
    for group in changes.chunk_by(|a, b| b.old_start - a.old_end <= 2 * AROUND) {
        let (first, last) = (group[0], group[group.len() - 1]);
        let before = first.old_start.min(AROUND);
        let after = (old.len() - last.old_end).min(AROUND);
        let (old_start, new_start) = (first.old_start - before, first.new_start - before);
        let (old_len, new_len) = (last.old_end + after - old_start, last.new_end + after - new_start);
        let place = |start: usize, len: usize| match len {
            0 => sys::alloc::format!("{start},0"),
            1 => sys::alloc::format!("{}", start + 1),
            _ => sys::alloc::format!("{},{len}", start + 1),
        };
        let _ = writeln!(out, "@@ -{} +{} @@", place(old_start, old_len), place(new_start, new_len));
        let mut done = old_start;
        for change in group {
            mark(out, b" ", &old[done..change.old_start]);
            mark(out, b"-", &old[change.old_start..change.old_end]);
            mark(out, b"+", &new[change.new_start..change.new_end]);
            done = change.old_end;
        }
        mark(out, b" ", &old[done..done + after]);
    }
}

fn compare(old: &[Vec<u8>], new: &[Vec<u8>]) -> Vec<Change> {
    // Equal lines at both ends need no table.
    let start = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let (old, new) = (&old[start..], &new[start..]);
    let end = old.iter().rev().zip(new.iter().rev()).take_while(|(a, b)| a == b).count();
    let (old, new) = (&old[..old.len() - end], &new[..new.len() - end]);

    // same[at(i, j)] is the most lines that old[i..] and new[j..] can share, in order.
    // shortcut: takes 4 bytes for each pair of lines; use Myers' algorithm for big files that differ a lot
    let mut same = vec![0u32; (old.len() + 1) * (new.len() + 1)];
    let at = |i: usize, j: usize| i * (new.len() + 1) + j;
    for i in (0..old.len()).rev() {
        for j in (0..new.len()).rev() {
            same[at(i, j)] = if old[i] == new[j] {
                same[at(i + 1, j + 1)] + 1
            } else {
                same[at(i + 1, j)].max(same[at(i, j + 1)])
            };
        }
    }

    let mut changes = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < old.len() || j < new.len() {
        let (old_start, new_start) = (i, j);
        while i < old.len() || j < new.len() {
            if i < old.len() && j < new.len() && old[i] == new[j] {
                break;
            }
            if j == new.len() || i < old.len() && same[at(i + 1, j)] >= same[at(i, j + 1)] {
                i += 1;
            } else {
                j += 1;
            }
        }
        if (i, j) != (old_start, new_start) {
            changes.push(Change {
                old_start: start + old_start,
                old_end: start + i,
                new_start: start + new_start,
                new_end: start + j,
            });
        }
        while i < old.len() && j < new.len() && old[i] == new[j] {
            (i, j) = (i + 1, j + 1);
        }
    }
    changes
}
