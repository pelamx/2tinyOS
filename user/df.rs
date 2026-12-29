//! Shows how full the disk is: df [-h]
#![no_std]
#![no_main]

mod sys;

use sys::Options;
use sys::alloc::format;

fn main(args: &str) {
    let options = Options::new(args, "h", 0, "df [-h okunaklı boyut]");
    let total = match sys::disk_size() {
        Ok(total) => total,
        Err(error) => return eprintln!("{}", error.text()),
    };
    // Files take whole blocks. The file system's own list is not counted.
    let used: usize = sys::list("/").unwrap_or_default().iter().map(|entry| entry.size.next_multiple_of(4096)).sum();
    let show = |size: usize| if options.has('h') { sys::human(size) } else { format!("{size}") };
    println!("toplam\tdolu\tboş\tdoluluk");
    println!("{}\t{}\t{}\t%{}", show(total), show(used), show(total.saturating_sub(used)), used * 100 / total.max(1));
}
