//! Waits: sleep TIME..., for example 2, 0.5, 3m or 1h
#![no_std]
#![no_main]

mod sys;

use sys::Options;

fn main(args: &str) {
    let options = Options::new(args, "", 1, "sleep <süre>..., örneğin 2, 0.5, 3m, 1h");
    let total = options.names.iter().try_fold(0usize, |total, name| total.checked_add(milliseconds(name)?));
    match total {
        Some(total) => sys::sleep_ms(total),
        None => options.fail(),
    }
}

fn milliseconds(text: &str) -> Option<usize> {
    let number = text.trim_end_matches(['s', 'm', 'h', 'd']);
    let unit = match &text[number.len()..] {
        "" | "s" => 1,
        "m" => 60,
        "h" => 60 * 60,
        "d" => 24 * 60 * 60,
        _ => return None,
    };
    let (whole, fraction) = number.split_once('.').unwrap_or((number, ""));
    let whole: usize = if whole.is_empty() && !fraction.is_empty() { 0 } else { whole.parse().ok()? };
    let mut ms = whole.checked_mul(1000)?;
    let mut value = 100;
    for digit in fraction.chars() {
        ms = ms.checked_add(digit.to_digit(10)? as usize * value)?;
        value /= 10;
    }
    ms.checked_mul(unit)
}
