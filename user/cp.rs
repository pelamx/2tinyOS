//! Copies a file: cp OLD NEW
#![no_std]
#![no_main]

mod sys;

fn main(args: &str) {
    let Some((old, new)) = args.split_once(' ') else {
        return println!("kullanım: cp <ad> <yeni ad>");
    };
    if let Err(error) = sys::write_file(new.trim(), sys::load(old)) {
        println!("{}", error.text());
    }
}
