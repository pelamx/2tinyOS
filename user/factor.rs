//! Prints the prime factors of numbers: factor NUMBER...
#![no_std]
#![no_main]

mod sys;

use sys::Options;

fn main(args: &str) {
    let options = Options::new(args, "", 1, "factor <sayı>...");
    for name in &options.names {
        let Some(mut rest) = name.parse::<u64>().ok().filter(|&number| number > 0) else { options.fail() };
        print!("{rest}:");
        let mut divisor = 2;
        while divisor <= rest / divisor {
            if rest % divisor == 0 {
                print!(" {divisor}");
                rest /= divisor;
            } else {
                divisor += 1;
            }
        }
        if rest > 1 {
            print!(" {rest}");
        }
        println!();
    }
}
