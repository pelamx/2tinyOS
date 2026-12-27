//! What every user program needs: startup, system calls and printing.
#![allow(dead_code)]

use core::arch::asm;
use core::fmt;
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};

#[path = "../src/fs.rs"]
pub mod fs;
use fs::Error;

// Numbers match src/syscall.rs in the kernel.
const EXIT: usize = 0;
const WRITE: usize = 1;
const SLEEP: usize = 2;
const READ_KEY: usize = 3;
const READ_FILE: usize = 4;
const WRITE_FILE: usize = 5;
const SEND_FRAME: usize = 6;
const RECEIVE_FRAME: usize = 7;
const NET_ADDRESS: usize = 8;

fn syscall(number: usize, args: [usize; 4]) -> Result<usize, Error> {
    let ret: isize;
    // SAFETY: the kernel changes no register except a0, and memory only where the caller allows it.
    unsafe {
        asm!(
            "ecall",
            inlateout("a0") args[0] => ret,
            in("a1") args[1],
            in("a2") args[2],
            in("a3") args[3],
            in("a7") number,
        );
    }
    if ret < 0 { Err(Error::from_code(ret)) } else { Ok(ret as usize) }
}

pub fn exit() -> ! {
    let _ = syscall(EXIT, [0; 4]);
    unreachable!()
}

pub fn write(bytes: &[u8]) -> Result<(), Error> {
    syscall(WRITE, [bytes.as_ptr().addr(), bytes.len(), 0, 0]).map(|_| ())
}

/// A huge zeroed buffer. Each part takes real memory only once it is touched.
/// There is only one, so a second call panics.
pub fn memory() -> &'static mut [u8] {
    static TAKEN: AtomicBool = AtomicBool::new(false);
    assert!(!TAKEN.swap(true, Relaxed));
    // SAFETY: the kernel adds memory from this address on by itself; the stack is far above.
    unsafe { core::slice::from_raw_parts_mut(0x30_0000_0000 as *mut u8, 32 << 30) }
}

pub fn sleep_ms(ms: usize) {
    let _ = syscall(SLEEP, [ms, 0, 0, 0]);
}

/// Waits for a key. None means this program runs in the background and gets no keys.
pub fn read_key() -> Option<u8> {
    syscall(READ_KEY, [0; 4]).ok().map(|byte| byte as u8)
}

/// Fills the start of `buf` and returns the file's size.
pub fn read_file(name: &str, buf: &mut [u8]) -> Result<usize, Error> {
    syscall(READ_FILE, [name.as_ptr().addr(), name.len(), buf.as_mut_ptr().addr(), buf.len()])
}

/// Reads a whole file into memory(), or ends the program with a message.
pub fn load(name: &str) -> &'static [u8] {
    let memory = memory();
    match read_file(name, memory) {
        Ok(size) => &memory[..size],
        Err(error) => {
            crate::println!("{name}: {}", error.text());
            exit()
        }
    }
}

pub fn write_file(name: &str, data: &[u8]) -> Result<(), Error> {
    syscall(WRITE_FILE, [name.as_ptr().addr(), name.len(), data.as_ptr().addr(), data.len()]).map(|_| ())
}

/// The network card's hardware address.
pub fn net_address() -> Result<[u8; 6], Error> {
    let mut address = [0; 6];
    syscall(NET_ADDRESS, [address.as_mut_ptr().addr(), 0, 0, 0])?;
    Ok(address)
}

/// Sends an Ethernet frame of at most 1514 bytes.
pub fn send_frame(frame: &[u8]) -> Result<(), Error> {
    syscall(SEND_FRAME, [frame.as_ptr().addr(), frame.len(), 0, 0]).map(|_| ())
}

/// Copies the oldest received frame into `buf` and returns its size, or 0 at once if there is none.
pub fn receive_frame(buf: &mut [u8; 1514]) -> Result<usize, Error> {
    syscall(RECEIVE_FRAME, [buf.as_mut_ptr().addr(), buf.len(), 0, 0])
}

/// Collects a whole print! before writing it, so other tasks' text cannot get in between.
pub struct Line {
    pub bytes: [u8; 256],
    pub len: usize,
}

impl Line {
    pub fn flush(&mut self) {
        let _ = write(&self.bytes[..self.len]);
        self.len = 0;
    }
}

impl fmt::Write for Line {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        for &byte in s.as_bytes() {
            if self.len == self.bytes.len() {
                self.flush();
            }
            self.bytes[self.len] = byte;
            self.len += 1;
        }
        Ok(())
    }
}

#[macro_export]
macro_rules! print {
    ($($arg:tt)*) => {{
        use core::fmt::Write;
        let mut line = $crate::sys::Line { bytes: [0; 256], len: 0 };
        let _ = write!(line, $($arg)*);
        line.flush();
    }};
}

#[macro_export]
macro_rules! println {
    () => { $crate::print!("\n") };
    ($($arg:tt)*) => { $crate::print!("{}\n", format_args!($($arg)*)) };
}

#[unsafe(no_mangle)]
extern "C" fn _start(args: *const u8, len: usize) -> ! {
    // SAFETY: the kernel puts the arguments on the stack above the first frame.
    let args = unsafe { core::slice::from_raw_parts(args, len) };
    crate::main(str::from_utf8(args).unwrap_or(""));
    exit()
}

#[panic_handler]
fn panic(_info: &core::panic::PanicInfo) -> ! {
    let _ = write("program çöktü\n".as_bytes());
    exit()
}
