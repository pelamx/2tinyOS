//! Clears the screen.
#![no_std]
#![no_main]

mod sys;

fn main(_: &str) {
    print!("\x1b[H\x1b[2J");
}
