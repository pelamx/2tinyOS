//! Prints how long the system has been running.
#![no_std]
#![no_main]

mod sys;

fn main(_: &str) {
    println!("{} saniyedir açık", sys::uptime_ms() / 1000);
}
