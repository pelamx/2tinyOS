//! Tries to reach kernel memory, first through system calls and then directly. With the word job it tries
//! to get into somebody else's job instead.
#![no_std]
#![no_main]

mod sys;

use core::slice;
use sys::fs::Error;

const KERNEL: *mut u8 = 0x8020_4000 as *mut u8;

fn main(args: &str) {
    if args == "job" {
        return join_later_job();
    }
    // SAFETY: none of this is safe, on purpose; the kernel must refuse it or stop this program.
    unsafe {
        if sys::write(slice::from_raw_parts(KERNEL, 16)) == Err(Error::BadAddress) {
            println!("çekirdek, kendi belleğini yazdırmayı reddetti");
        }
        if sys::read_file("/bin/hello", slice::from_raw_parts_mut(KERNEL, 65536)) == Err(Error::BadAddress) {
            println!("çekirdek, kendi belleğinin üstüne dosya okumayı reddetti");
        }
        if sys::send_frame(slice::from_raw_parts(KERNEL, 60)) == Err(Error::BadAddress) {
            println!("çekirdek, kendi belleğini ağa göndermeyi reddetti");
        }
        KERNEL.read_volatile();
    }
    println!("koruma çalışmadı!");
}

/// Tries to put a program into a job that somebody else will start later, to get their keyboard.
fn join_later_job() {
    const LATER: usize = 1_000_000;
    sys::start_session(); // a program that has a job cannot choose another one
    let Ok(id) = sys::spawn(&["loop".into()], sys::INPUT, sys::OUTPUT, LATER) else { return };
    // This stops everything in the job, so it finds nothing if the kernel refused.
    if sys::kill(LATER) == Err(Error::NotFound) {
        println!("çekirdek, başkasının işine girmeyi reddetti");
        let _ = sys::kill(id);
    } else {
        println!("koruma çalışmadı!");
    }
}
