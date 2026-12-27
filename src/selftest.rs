//! The crash command. It breaks one memory protection on purpose; each of these must end in a trap.

use core::arch::asm;
use core::hint::black_box;

use crate::print;

pub fn crash(kind: &[u8]) {
    match kind {
        // SAFETY: nothing is mapped at address 0.
        b"okuma" => unsafe { asm!("lb {}, 0(zero)", out(reg) _) },
        // SAFETY: kernel code is mapped read-only.
        b"kod" => unsafe { asm!("sb zero, 0({})", in(reg) crash as *const ()) },
        b"veri" => {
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
