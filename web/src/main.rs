//! Fetches a page: web https://example.com/path. Into a pipe or a file goes only the page itself.
#![no_std]
#![no_main]

mod http;
mod net;
#[path = "../../user/sys.rs"]
mod sys;
mod tls;

use sys::alloc::vec::Vec;

fn main(url: &str) {
    if url.is_empty() || url == "--help" {
        return println!("kullanım: web <adres>");
    }
    let write = |data: &[u8]| sys::write(data).map_err(|error| error.text());
    let mut previous = 0;
    let result = if sys::has_output() {
        http::get_page(url, write)
    } else {
        http::get(url, |data| write(&printable(data, &mut previous)))
    };
    if let Err(error) = result {
        eprintln!("{error}");
    }
}

/// Leaves out control characters, which could otherwise take over the terminal.
fn printable(data: &[u8], previous: &mut u8) -> Vec<u8> {
    let mut text = Vec::with_capacity(data.len());
    for &byte in data {
        let is_control = (byte < b' ' && byte != b'\n' && byte != b'\t')
            || byte == 0x7f
            || (*previous == 0xc2 && (0x80..0xa0).contains(&byte));
        *previous = byte;
        if !is_control {
            text.push(byte);
        }
    }
    text
}
