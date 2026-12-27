//! Tries to reach kernel memory, first through system calls and then directly.
#![no_std]
#![no_main]

mod sys;

use core::slice;
use sys::fs::{Error, MAX_SIZE};

const KERNEL: *mut u8 = 0x8020_2000 as *mut u8;

fn main(_args: &str) {
    // SAFETY: none of this is safe, on purpose; the kernel must refuse it or stop this program.
    unsafe {
        if sys::write(slice::from_raw_parts(KERNEL, 16)) == Err(Error::BadAddress) {
            println!("çekirdek, kendi belleğini yazdırmayı reddetti");
        }
        if sys::read_file("hello", slice::from_raw_parts_mut(KERNEL, MAX_SIZE)) == Err(Error::BadAddress) {
            println!("çekirdek, kendi belleğinin üstüne dosya okumayı reddetti");
        }
        if sys::send_frame(slice::from_raw_parts(KERNEL, 60)) == Err(Error::BadAddress) {
            println!("çekirdek, kendi belleğini ağa göndermeyi reddetti");
        }
        KERNEL.read_volatile();
    }
    println!("koruma çalışmadı!");
}
