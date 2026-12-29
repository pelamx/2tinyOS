//! Calls into OpenSBI, the firmware running beneath the kernel, and printing through it.

use core::arch::asm;

use crate::pipe;

fn call(extension: usize, function: usize, arg0: usize, arg1: usize) -> isize {
    let ret: isize;
    // SAFETY: SBI preserves every register except a0 and a1.
    unsafe {
        asm!(
            "ecall",
            inlateout("a0") arg0 => ret,
            inlateout("a1") arg1 => _,
            in("a6") function,
            in("a7") extension,
        );
    }
    ret
}

pub fn put_byte(byte: u8) {
    if !pipe::catch(byte) {
        call(0x01, 0, byte as usize, 0);
    }
}

/// Returns a typed key, if there is one.
// shortcut: callers poll this on each 10 ms timer tick; use UART interrupts when that delay matters
pub fn poll_byte() -> Option<u8> {
    u8::try_from(call(0x02, 0, 0, 0)).ok()
}

pub fn set_timer(deadline: u64) {
    call(0x54494d45, 0, deadline as usize, 0); // "TIME" extension
}

pub const ALREADY_STARTED: isize = -6;

/// Starts another core at `entry` with `arg` in a1; returns 0 or an error.
pub fn start_core(id: usize, entry: usize, arg: usize) -> isize {
    let ret;
    // SAFETY: the "HSM" extension preserves every register except a0 and a1.
    unsafe {
        asm!("ecall", inlateout("a0") id => ret, inlateout("a1") entry => _, in("a2") arg, in("a6") 0, in("a7") 0x48534d)
    };
    ret
}

pub fn shutdown() -> ! {
    call(0x53525354, 0, 0, 0); // "SRST" extension, type 0 = shutdown
    loop {
        core::hint::spin_loop();
    }
}

/// What print! accepts. It replaces core::fmt, which is many times larger.
pub trait Show {
    fn show(self);
}

impl Show for &[u8] {
    fn show(self) {
        self.iter().copied().for_each(put_byte);
    }
}

impl Show for &str {
    fn show(self) {
        self.as_bytes().show();
    }
}

impl Show for usize {
    fn show(self) {
        if self >= 10 {
            (self / 10).show();
        }
        put_byte(b'0' + (self % 10) as u8);
    }
}

pub struct Hex(pub usize);

impl Show for Hex {
    fn show(self) {
        if self.0 >= 16 {
            Hex(self.0 / 16).show();
        } else {
            "0x".show();
        }
        put_byte(b"0123456789abcdef"[self.0 % 16]);
    }
}

/// Prints its arguments one after another.
#[macro_export]
macro_rules! print {
    ($($part:expr),+ $(,)?) => {
        { $($crate::sbi::Show::show($part);)+ }
    };
}
