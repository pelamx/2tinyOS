//! Prints how much memory is free.
#![no_std]
#![no_main]

mod sys;

fn main(_: &str) {
    println!("{} KB boş", sys::free_memory());
}
