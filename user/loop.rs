//! Never ends and never gives up the CPU by itself.
#![no_std]
#![no_main]

mod sys;

fn main(_args: &str) {
    loop {
        core::hint::spin_loop();
    }
}
