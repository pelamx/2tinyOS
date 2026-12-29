//! Counts the lines, words, characters and bytes of files: wc [-lwmc] FILE...
#![no_std]
#![no_main]

mod sys;

use sys::Options;

fn main(args: &str) {
    let options = Options::new(args, "<lwmc", 1, "wc [-l satır] [-w kelime] [-m karakter] [-c bayt] <ad>...");
    let mut total = [0; 4];
    let show = |numbers: [usize; 4], name: &str| {
        let [lines, words, _, bytes] = numbers;
        if !"lwmc".chars().any(|option| options.has(option)) {
            print!("{lines} satır, {words} kelime, {bytes} bayt");
            return if options.names.len() > 1 { println!("\t{name}") } else { println!() };
        }
        let mut separator = "";
        for (option, number) in "lwmc".chars().zip(numbers) {
            if options.has(option) {
                print!("{separator}{number}");
                separator = " ";
            }
        }
        // The input has no name.
        if name != "-" {
            print!(" {name}");
        }
        println!();
    };
    for (name, data) in options.files() {
        let lines = data.iter().filter(|&&byte| byte == b'\n').count();
        let words = data.split(u8::is_ascii_whitespace).filter(|word| !word.is_empty()).count();
        let characters = data.iter().filter(|&&byte| byte & 0xc0 != 0x80).count();
        let numbers = [lines, words, characters, data.len()];
        show(numbers, name);
        total.iter_mut().zip(numbers).for_each(|(total, number)| *total += number);
    }
    if options.names.len() > 1 {
        show(total, "toplam");
    }
}
