//! Shows what a program asks the kernel for: strace PROGRAM [ARGUMENT...]
#![no_std]
#![no_main]

mod sys;

use core::fmt::Write;
use sys::alloc::{format, string::String, vec::Vec};
use sys::fs::{Error, NAME_SIZE};

/// The names of the system calls at their numbers, and what to show: 0 to 3 is an argument, o is the last
/// one in octal. The first two arguments may be a text (p), data (b) or a place for data (r), and so may
/// the last two (q, d and R).
const CALLS: [(&str, &str); 36] = [
    ("exit", "0"),
    ("write", "b2"),
    ("sleep", "0"),
    ("read_key", "0"),
    ("read_file", "pR"),
    ("write_file", "pd"),
    ("send_frame", "1"),
    ("receive_frame", "1"),
    ("net_address", ""),
    ("list", "p"),
    ("make_folder", "p"),
    ("remove", "p2"),
    ("rename", "pq"),
    ("time", ""),
    ("disk_size", ""),
    ("read_input", "r2"),
    ("pipes", ""),
    ("random", "1"),
    ("pipe", "0"),
    ("close", "0"),
    ("spawn", "p"),
    ("wait", "0"),
    ("foreground", "0"),
    ("kill", "0"),
    ("fill", "p2"),
    ("save", "p2"),
    ("change_folder", "p"),
    ("get_folder", "r"),
    ("tasks", "1"),
    ("memory", ""),
    ("shutdown", ""),
    ("set_time", "p2"),
    ("set_rights", "p2o"),
    ("get_users", ""),
    ("set_user", "0"),
    ("start_session", ""),
];

/// A report has six numbers and the start of two texts.
const REPORT: usize = 6 * 8 + 2 * NAME_SIZE;
/// How much of data is shown.
const MOST: usize = 32;

fn main(args: &str) {
    let words = sys::words(args);
    if words.first().is_none_or(|word| word.starts_with('-')) {
        return eprintln!("kullanım: strace <program> [parametre...]\n  programın çekirdekten istediklerini yazar; başlattığı programlar izlenmez, dosyaya yazmak için 2> ad");
    }
    let started = sys::make_pipe(4096).and_then(|(reader, writer)| {
        let id = sys::spawn_traced(&words, writer);
        // The reports end when the program does, and not only when this one does.
        sys::close(writer);
        Ok((reader, id?))
    });
    let (reader, id) = match started {
        Ok(started) => started,
        Err(error) => return sys::complain(&words[0], error),
    };
    sys::set_foreground(id);
    let mut data = Vec::new();
    let mut part = [0; 4096];
    while let Ok(len @ 1..) = sys::read_from(reader, &mut part) {
        data.extend_from_slice(&part[..len]);
        let whole = data.len() - data.len() % REPORT;
        data[..whole].chunks(REPORT).for_each(|report| eprintln!("{}", describe(report)));
        data.drain(..whole);
    }
    if !data.is_empty() {
        eprintln!("bellek doldu, gerisi eksik");
    }
    let status = sys::wait(id);
    eprintln!("bitti, durum {status}");
    sys::set_status(status);
}

fn describe(report: &[u8]) -> String {
    let (numbers, texts) = report.split_at(6 * 8);
    let number = |i: usize| numbers[i * 8..][..8].try_into().map_or(0, usize::from_le_bytes);
    let (first, second) = texts.split_at(NAME_SIZE);
    let result = number(5) as isize;
    let done = result.max(0) as usize;
    let Some((name, shown)) = CALLS.get(number(0)) else { return format!("{}(?) = {result}", number(0)) };
    let shown = shown.chars().map(|kind| match kind {
        'p' => quote(first, number(2), NAME_SIZE),
        'b' => quote(first, number(2), MOST),
        'r' => quote(first, done, MOST),
        'q' => quote(second, number(4), NAME_SIZE),
        'd' => quote(second, number(4), MOST),
        'R' => quote(second, done, MOST),
        _ => match number(1 + kind.to_digit(10).unwrap_or(3) as usize) {
            // What set_rights does not change.
            usize::MAX => "-".into(),
            value if kind == 'o' => format!("{value:o}"),
            value => format!("{value}"),
        },
    });
    let mut line = format!("{name}({}) = ", shown.collect::<Vec<_>>().join(", "));
    let _ = if result < 0 { write!(line, "{}", Error::from_code(result).text()) } else { write!(line, "{result}") };
    line
}

/// The start of a text, without anything that could take over the terminal.
fn quote(text: &[u8], len: usize, most: usize) -> String {
    let rest = if len > most { "..." } else { "" };
    format!("\"{}\"{rest}", String::from_utf8_lossy(&text[..len.min(most)]).escape_debug())
}
