//! Waits: sleep SECONDS
#![no_std]
#![no_main]

mod sys;

fn main(args: &str) {
    match args.parse::<usize>() {
        Ok(seconds) => sys::sleep_ms(seconds.saturating_mul(1000)),
        Err(_) => println!("kullanım: sleep <saniye>"),
    }
}
