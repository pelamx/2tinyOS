//! Prints values in a given form: printf FORMAT [VALUE...], with %s %d %u %x %X %o %c %b %% and widths such as %-5s %05d
#![no_std]
#![no_main]

mod sys;

use core::fmt::Write;
use sys::Out;
use sys::alloc::format;
use sys::alloc::string::String;

fn main(args: &str) {
    let words = sys::words(args);
    let Some((form, values)) = words.split_first() else {
        return eprintln!("kullanım: printf <biçim> [değer...], örneğin printf '%-5s %03d\\n' elma 7");
    };
    let mut values = values.iter();
    let mut out = Out::default();
    // The form is used again as long as there are values.
    loop {
        let before = values.len();
        if let Err(message) = print(form, &mut values, &mut out) {
            out.flush();
            return eprintln!("\n{message}");
        }
        if values.len() == 0 || values.len() == before {
            return;
        }
    }
}

fn print(form: &str, values: &mut core::slice::Iter<String>, out: &mut Out) -> Result<(), &'static str> {
    let mut rest = form.chars().peekable();
    while let Some(c) = rest.next() {
        if c == '\\' {
            sys::escape(&mut rest, out);
            continue;
        }
        if c != '%' {
            let _ = out.write_char(c);
            continue;
        }
        let (mut is_left, mut has_zeros, mut has_plus) = (false, false, false);
        while let Some(flag) = rest.next_if(|c| "-0+".contains(*c)) {
            match flag {
                '-' => is_left = true,
                '0' => has_zeros = true,
                _ => has_plus = true,
            }
        }
        let number = |rest: &mut core::iter::Peekable<core::str::Chars>| {
            let mut number = None;
            while let Some(digit) = rest.next_if(char::is_ascii_digit) {
                let digit = digit.to_digit(10).unwrap_or(0) as usize;
                number = Some((number.unwrap_or(0usize) * 10 + digit).min(10_000));
            }
            number
        };
        let width = number(&mut rest).unwrap_or(0);
        let precision = if rest.next_if_eq(&'.').is_some() { Some(number(&mut rest).unwrap_or(0)) } else { None };
        let kind = rest.next().ok_or("biçim yarım kaldı")?;
        if kind == '%' {
            out.put(b"%");
            continue;
        }
        let value = values.next().map_or("", |value| value);
        let integer = || if value.is_empty() { Ok(0) } else { value.parse::<i64>().map_err(|_| "sayı bekleniyordu") };
        let text = match kind {
            's' => value.chars().take(precision.unwrap_or(usize::MAX)).collect(),
            'c' => value.chars().take(1).collect(),
            'b' => {
                let mut chars = value.chars().peekable();
                while let Some(c) = chars.next() {
                    if c == '\\' {
                        sys::escape(&mut chars, out);
                    } else {
                        let _ = out.write_char(c);
                    }
                }
                continue;
            }
            'd' | 'i' if has_plus => format!("{:+}", integer()?),
            'd' | 'i' => format!("{}", integer()?),
            'u' => format!("{}", integer()? as u64),
            'x' => format!("{:x}", integer()?),
            'X' => format!("{:X}", integer()?),
            'o' => format!("{:o}", integer()?),
            _ => return Err("bilinmeyen biçim"),
        };
        let missing = width.saturating_sub(text.chars().count());
        let is_number = !matches!(kind, 's' | 'c');
        if has_zeros && is_number && !is_left {
            let digits = text.trim_start_matches(['-', '+']);
            let _ = write!(out, "{}{}{digits}", &text[..text.len() - digits.len()], "0".repeat(missing));
        } else if is_left {
            let _ = write!(out, "{text}{}", " ".repeat(missing));
        } else {
            let _ = write!(out, "{}{text}", " ".repeat(missing));
        }
    }
    Ok(())
}
