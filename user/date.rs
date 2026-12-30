//! Shows the date and time: date [-I] [+FORM], with %Y %m %d %H %M %S %y %e %j %a %A %b %B %u %s %F %T %D %n %t %%
#![no_std]
#![no_main]

mod calendar;
mod sys;

use calendar::show;
use sys::Out;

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
