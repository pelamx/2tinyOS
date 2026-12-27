//! Shows the bytes of a file: hex FILE
#![no_std]
#![no_main]

mod sys;

fn main(name: &str) {
    for (i, line) in sys::load(name).chunks(16).enumerate() {
        print!("{:08x} ", i * 16);
        for byte in line {
            print!(" {byte:02x}");
        }
        print!("{:1$}", "", (16 - line.len()) * 3 + 2);
        for &byte in line {
            print!("{}", if (b' '..0x7f).contains(&byte) { byte as char } else { '.' });
        }
        println!();
    }
}
