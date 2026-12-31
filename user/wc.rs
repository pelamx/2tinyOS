//! Counts the lines, words, characters and bytes of files: wc [-lwmc] FILE...
#![no_std]
#![no_main]

mod sys;

use sys::{Options, Out};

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
    for name in &options.names {
        let mut numbers = [0; 4];
        let mut in_word = false;
        let is_read = sys::each_part(name, &mut Out::default(), |_, data| {
            for byte in data {
                let is_space = byte.is_ascii_whitespace();
                numbers[0] += (*byte == b'\n') as usize;
                numbers[1] += (!is_space && !in_word) as usize;
                numbers[2] += (byte & 0xc0 != 0x80) as usize;
                in_word = !is_space;
            }
            numbers[3] += data.len();
            true
        });
        if !is_read {
            continue;
        }
        show(numbers, name);
        total.iter_mut().zip(numbers).for_each(|(total, number)| *total += number);
    }
    if options.names.len() > 1 {
        show(total, "toplam");
    }
}
