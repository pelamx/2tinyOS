//! Prints the lines that match a pattern: grep [-ivncwxolLhHrEF] [-m N] [-A N] [-B N] [-C N] PATTERN FILE...
#![no_std]
#![no_main]

mod sys;

mod regex;

use core::fmt::Write;
use regex::{Kind, Regex, group};
use sys::alloc::{collections::VecDeque, vec::Vec};
use sys::{Options, Out};

const USAGE: &str = "grep [seçenekler] <desen> <ad>...
  -i büyük/küçük harf ayırmaz  -v uymayan satırlar  -n satır no  -c yalnızca sayı
  -w tam kelime  -x tam satır  -o yalnızca uyan kısım  -l uyan dosyalar  -L uymayan dosyalar
  -r klasörlerin içi  -h/-H dosya adı yok/var  -E genişletilmiş desen  -F düz yazı  -m <n> en fazla  -q yazmaz, yalnızca $? değişir
  -A/-B/-C <n> sonraki/önceki/iki yandaki satırlar  -e <desen>";

fn main(args: &str) {
    let mut options = Options::new(args, "ivncwxolLhHrREFqsm:A:B:C:e:", 1, USAGE);
    let is_recursive = options.has('r') || options.has('R');
    let pattern = match options.value('e') {
        Some(pattern) => pattern.into(),
        None => options.names.remove(0),
    };
    if options.names.is_empty() {
        let has_input = sys::has_input();
        if !is_recursive && !has_input {
            options.fail();
        }
        options.names.push(if is_recursive { "." } else { "-" }.into());
    }
    let has_names = (options.names.len() > 1 || is_recursive || options.has('H')) && !options.has('h');
    options.names = sys::walk(&options.names, is_recursive);
    let kind = match () {
        _ if options.has('F') => Kind::Fixed,
        _ if options.has('E') => Kind::Extended,
        _ => Kind::Basic,
    };
    let Some(mut regex) = Regex::new(&pattern, kind, options.has('i')) else {
        return eprintln!("desen hatalı: {pattern}");
    };
    if options.has('w') {
        regex.whole_word();
    }
    if options.has('x') {
        regex.whole_line();
    }
    let around = options.number('C').unwrap_or(0);
    let (after, before) = (options.number('A').unwrap_or(around), options.number('B').unwrap_or(around));
    let most = options.number('m').unwrap_or(usize::MAX);

    let mut out = Out::default();
    let mut was_shown = false;
    let mut has_match = false;
    // Without -c, one match is all these need.
    let is_short = options.has('l') || options.has('L') || options.has('q');
    let is_quiet = options.has('c') || is_short;
    for name in &options.names {
        let mut is_binary = false;
        let mut count = 0;
        let mut i: usize = 0;
        // The last lines, in case one of the next matches.
        let mut held: VecDeque<Vec<u8>> = VecDeque::new();
        // The first line that was not printed yet, and how many lines after a match are still due.
        let (mut next, mut due) = (0, 0);
        let is_read = sys::each_line(name, &mut out, |out, line| {
            let is_match = count < most && regex.find(line, 0).is_some() != options.has('v');
            count += is_match as usize;
            is_binary |= line.contains(&0);
            if is_quiet || is_binary {
                return count < most && !(is_short && count > 0);
            }
            let start = i.saturating_sub(before).max(next);
            let is_gap = was_shown && (start > next || next == 0);
            if is_match && !options.has('o') && before + after > 0 && is_gap {
                out.line(b"--");
            }
            let mut show = |i: usize, mark: char, text: &[u8]| {
                if has_names {
                    let _ = write!(out, "{name}{mark}");
                }
                if options.has('n') {
                    let _ = write!(out, "{}{mark}", i + 1);
                }
                out.line(text);
            };
            if is_match && options.has('o') {
                let mut at = 0;
                while !options.has('v')
                    && let Some(places) = regex.find(line, at)
                {
                    let part = group(line, &places, 0);
                    if !part.is_empty() {
                        show(i, ':', part);
                    }
                    at = places[1] + part.is_empty() as usize;
                    if at > line.len() {
                        break;
                    }
                }
            } else if is_match {
                let first = i - held.len();
                (start..i).for_each(|i| show(i, '-', &held[i - first]));
                show(i, ':', line);
                (next, due, was_shown) = (i + 1, after, true);
            } else if due > 0 {
                show(i, '-', line);
                (next, due) = (i + 1, due - 1);
            }
            if before > 0 {
                if held.len() == before {
                    held.pop_front();
                }
                held.push_back(line.into());
            }
            i += 1;
            count < most || due > 0
        });
        if !is_read {
            continue;
        }
        has_match |= count > 0;
        if options.has('q') {
            if has_match {
                break;
            }
            continue;
        }
        if options.has('l') || options.has('L') {
            if (count > 0) == options.has('l') {
                out.line(name.as_bytes());
            }
        } else if options.has('c') {
            if has_names {
                let _ = write!(out, "{name}:");
            }
            let _ = writeln!(out, "{count}");
        } else if is_binary && count > 0 {
            let _ = writeln!(out, "{name}: metin olmayan dosya uyuyor");
        }
    }
    if !has_match {
        sys::set_status(1);
    }
}
