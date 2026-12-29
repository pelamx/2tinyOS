//! Names the system: uname [-asrm]
#![no_std]
#![no_main]

mod sys;

use sys::Options;

fn main(args: &str) {
    let options = Options::new(args, "asrm", 0, "uname [-s ad] [-r sürüm] [-m işlemci] [-a hepsi]");
    let parts = [('s', "2tinyOS"), ('r', "0.1.0"), ('m', "riscv64")];
    let has_none = parts.iter().all(|(option, _)| !options.has(*option)) && !options.has('a');
    let mut separator = "";
    for (option, text) in parts {
        if options.has(option) || options.has('a') || has_none && option == 's' {
            print!("{separator}{text}");
            separator = " ";
        }
    }
    println!();
}
