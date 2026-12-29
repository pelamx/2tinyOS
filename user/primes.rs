//! Counts the primes below a number: primes N
#![no_std]
#![no_main]

mod sys;

fn main(args: &str) {
    let Ok(limit) = args.parse::<usize>() else {
        eprintln!("kullanım: primes <sayı>");
        return;
    };
    let is_prime = |n: &usize| (2..).take_while(|d| d * d <= *n).all(|d| n % d != 0);
    let count = (2..limit).filter(is_prime).count();
    println!("{limit} sayısından küçük {count} asal var");
}
