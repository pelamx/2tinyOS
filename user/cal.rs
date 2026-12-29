//! Shows a calendar: cal [[MONTH] YEAR]
#![no_std]
#![no_main]

mod calendar;
mod sys;

use calendar::{MONTHS, date};
use sys::Options;

fn main(args: &str) {
    let options = Options::new(args, "", 0, "cal [[ay] yıl]");
    let number = |text: &str| text.parse::<i64>().unwrap_or_else(|_| options.fail());
    let today = sys::time().map(|seconds| date(seconds as i64 / 86_400));
    let (year, months) = match options.names.as_slice() {
        [] => match today {
            Some((year, month, _)) => (year, month..=month),
            None => return eprintln!("saat yok; cal <ay> <yıl> yaz"),
        },
        [year] => (number(year), 1..=12),
        [month, year] => (number(year), number(month) as usize..=number(month) as usize),
        _ => options.fail(),
    };
    if !(1..=9999).contains(&year) || *months.start() < 1 || *months.end() > 12 {
        options.fail();
    }
    for month in months {
        show(year, month);
    }
}

fn show(year: i64, month: usize) {
    let title = sys::alloc::format!("{} {year}", MONTHS[month - 1]);
    println!("{title:^20}\nPt Sa Ça Pe Cu Ct Pz");
    // 1970 to the year, and then day by day.
    let mut day = (year - 1970) * 365 + (year - 1).div_euclid(4) - (year - 1).div_euclid(100) + (year - 1).div_euclid(400) - 477;
    while date(day).1 != month {
        day += 1;
    }
    // Monday is 0; 1 January 1970 was a Thursday.
    let mut column = (day + 3).rem_euclid(7);
    print!("{:1$}", "", column as usize * 3);
    while date(day).1 == month {
        print!("{:2}{}", date(day).2, if column == 6 { "\n" } else { " " });
        column = (column + 1) % 7;
        day += 1;
    }
    println!("{}", if column == 0 { "" } else { "\n" });
}
