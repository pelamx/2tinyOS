//! Turns the system off.
#![no_std]
#![no_main]

mod sys;

fn main(_: &str) {
    sys::shutdown();
}
