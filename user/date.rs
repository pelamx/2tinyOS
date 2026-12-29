//! Shows the date and time: date [-I] [+FORM], with %Y %m %d %H %M %S %y %e %j %a %A %b %B %u %s %F %T %D %n %t %%
#![no_std]
#![no_main]

mod sys;

use core::fmt::Write;
use sys::Out;

const MONTHS: [&str; 12] =
    ["Ocak", "Şubat", "Mart", "Nisan", "Mayıs", "Haziran", "Temmuz", "Ağustos", "Eylül", "Ekim", "Kasım", "Aralık"];
/// The first day of 1970 was a Thursday.
const DAYS: [&str; 7] = ["Perşembe", "Cuma", "Cumartesi", "Pazar", "Pazartesi", "Salı", "Çarşamba"];
const SHORT_DAYS: [&str; 7] = ["Per", "Cum", "Cmt", "Paz", "Pzt", "Sal", "Çar"];

fn main(args: &str) {
    let words = sys::words(args);
    let form = match words.as_slice() {
        [] => "%e %B %Y %A %T",
        [word] if word == "-I" => "%F",
        [word] if word.starts_with('+') => &word[1..],
        _ => return eprintln!("kullanım: date [-I] [+biçim], örneğin date '+%d.%m.%Y %H:%M'"),
    };
    let Some(seconds) = sys::time() else {
        return eprintln!("saat yok");
    };
    let mut out = Out::default();
    show(form, seconds as i64, &mut out);
    out.put(b"\n");
}

fn show(form: &str, seconds: i64, out: &mut Out) {
    let day = seconds.div_euclid(86_400);
    let second = seconds.rem_euclid(86_400);
    let (hour, minute, second) = (second / 3600, second / 60 % 60, second % 60);
    let (year, month, of_month) = date(day);
    let week_day = day.rem_euclid(7) as usize;
    let mut chars = form.chars();
    while let Some(c) = chars.next() {
        if c != '%' {
            let _ = out.write_char(c);
            continue;
        }
        let _ = match chars.next() {
            Some('Y') => write!(out, "{year}"),
            Some('y') => write!(out, "{:02}", year % 100),
            Some('m') => write!(out, "{month:02}"),
            Some('d') => write!(out, "{of_month:02}"),
            Some('e') => write!(out, "{of_month}"),
            Some('H') => write!(out, "{hour:02}"),
            Some('M') => write!(out, "{minute:02}"),
            Some('S') => write!(out, "{second:02}"),
            Some('j') => {
                let first = (0..366).find(|&back| date(day - back) == (year, 1, 1)).unwrap_or(0);
                write!(out, "{:03}", first + 1)
            }
            Some('a') => write!(out, "{}", SHORT_DAYS[week_day]),
            Some('A') => write!(out, "{}", DAYS[week_day]),
            Some('b') => write!(out, "{}", MONTHS[month - 1].chars().take(3).collect::<sys::alloc::string::String>()),
            Some('B') => write!(out, "{}", MONTHS[month - 1]),
            Some('u') => write!(out, "{}", (week_day + 3) % 7 + 1),
            Some('s') => write!(out, "{seconds}"),
            Some('F') => {
                show("%Y-%m-%d", seconds, out);
                Ok(())
            },
            Some('T') => {
                show("%H:%M:%S", seconds, out);
                Ok(())
            },
            Some('D') => {
                show("%m/%d/%y", seconds, out);
                Ok(())
            },
            Some('n') => out.write_char('\n'),
            Some('t') => out.write_char('\t'),
            Some('%') => out.write_char('%'),
            Some(c) => write!(out, "%{c}"),
            None => out.write_char('%'),
        };
    }
}

/// Year, month and day of a day counted from 1 January 1970.
fn date(day: i64) -> (i64, usize, i64) {
    // Counts from 1 March of the year 0, so that leap days come last in their year.
    let day = day + 719_468;
    let era = day.div_euclid(146_097);
    let of_era = day.rem_euclid(146_097);
    let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let month = (5 * of_year + 2) / 153;
    let of_month = of_year - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    (year + era * 400 + (month <= 2) as i64, month as usize, of_month)
}
