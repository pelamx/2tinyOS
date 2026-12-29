//! Shows a calendar: cal [[MONTH] YEAR]
#![no_std]
#![no_main]

mod sys;

use sys::Options;

const MONTHS: [&str; 12] =
    ["Ocak", "Şubat", "Mart", "Nisan", "Mayıs", "Haziran", "Temmuz", "Ağustos", "Eylül", "Ekim", "Kasım", "Aralık"];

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
