//! The crash command. It breaks one memory protection on purpose; each of these must end in a trap.

use core::arch::asm;
use core::hint::black_box;
use core::sync::atomic::{AtomicU8, Ordering::Relaxed};

use crate::print;

/// The first letter of the wanted crash; 0 for none.
static WANTED: AtomicU8 = AtomicU8::new(0);

/// Lets the console crash, because its stack is the one with a guard page.
pub fn request(kind: &[u8]) {
    WANTED.store(kind.first().copied().unwrap_or(b'y'), Relaxed);
}

pub fn run() {
    match WANTED.swap(0, Relaxed) {
        0 => {}
        kind => crash(kind),
    }
}

fn crash(kind: u8) {
    match kind {
        // SAFETY: nothing is mapped at address 0.
        b'o' => unsafe { asm!("lb {}, 0(zero)", out(reg) _) },
        // SAFETY: kernel code is mapped read-only.
        b'k' => unsafe { asm!("sb zero, 0({})", in(reg) crash as *const ()) },
        b'v' => {
            let ret_instruction = black_box([0x8067_u32]);
            // SAFETY: the stack is mapped non-executable.
            unsafe { asm!("jalr {}", in(reg) &ret_instruction, clobber_abi("C")) }
        }
        _ => overflow(0),
    }
    print!("koruma çalışmadı!\n");
}

#[allow(unconditional_recursion)]
fn overflow(depth: usize) {
    let frame = black_box([depth; 64]);
    overflow(depth + 1);
    black_box(frame);
}
