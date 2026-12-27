//! Self-extracting boot stub. OpenSBI loads it at 0x80300000; it decompresses the kernel to
//! 0x80200000 and jumps there. The model and arithmetic coder match tools/squash.rs exactly.
#![no_std]
#![no_main]

use core::arch::{asm, global_asm};

global_asm!(
    ".section .text.boot, \"ax\"",
    ".global _start",
    "_start:",
    "    la sp, __stack_top",
    "    la t0, __bss_start",
    "    la t1, __bss_end",
    "1:  bgeu t0, t1, 2f",
    "    sd zero, 0(t0)",
    "    addi t0, t0, 8",
    "    j 1b",
    "2:  call inflate",
);

// The compiler may emit these; keep them tiny.
global_asm!(
    ".global memcpy, memset",
    "memcpy:", "    mv a3, a0", "    add a2, a1, a2",
    "3:  beq a1, a2, 4f", "    lb a4, 0(a1)", "    sb a4, 0(a3)",
    "    addi a1, a1, 1", "    addi a3, a3, 1", "    j 3b", "4:  ret",
    "memset:", "    mv a3, a0", "    add a2, a0, a2",
    "5:  beq a3, a2, 6f", "    sb a1, 0(a3)", "    addi a3, a3, 1", "    j 5b", "6:  ret",
);

const K: u64 = 0xffffffff9E3779B1u64;
const MASKS: [(u8, u32); 7] = [(0, 0), (17, 0), (3, 1), (2, 1), (4, 1), (8, 0), (10, 1)];
const BASE: u64 = 3;
const BOOST: u32 = 1;
const PAYLOAD: &[u8] = include_bytes!("payload.bin");
const TARGET: *mut u8 = 0x8020_0000 as *mut u8;

static mut TABLE: [u8; 1 << 20] = [0; 1 << 20];

#[unsafe(no_mangle)]
extern "C" fn inflate() -> ! {
    let len = u32::from_le_bytes([PAYLOAD[0], PAYLOAD[1], PAYLOAD[2], PAYLOAD[3]]) as usize;
    let inp = &PAYLOAD[4..];
    // SAFETY: inflate runs once and nothing else touches TABLE.
    let t = unsafe { &mut *&raw mut TABLE };
    // Earlier output bytes are the model's history; buf index i maps to TARGET[i-8], zero before that.
    let get = |i: usize| -> u64 {
        // SAFETY: only reads bytes already written this run.
        if i >= 8 { unsafe { *TARGET.add(i - 8) as u64 } } else { 0 }
    };
    let mut ipos = 0usize;
    let mut code: u32 = 0;
    for _ in 0..4 {
        let b = if ipos < inp.len() { inp[ipos] } else { 0 };
        ipos += 1;
        code = (code << 8) | b as u32;
    }
    let mut range: u32 = 0xFFFF_FFFF;
    let mut slots = [0usize; 16];
    for j in 0..len {
        let pos = 8 + j;
        let mut ctx: u64 = 2;
        let mut byte: u8 = 0;
        for _ in 0..8 {
            let mut n0 = BASE;
            let mut n1 = BASE;
            for i in 0..MASKS.len() {
                let (m, w) = MASKS[i];
                let mut h = ((m as u64) << 10) + ctx;
                let mut mm = m;
                let mut p = pos;
                loop {
                    p -= 1;
                    h = h.wrapping_add(get(p).wrapping_mul((mm as u64) & 1)).wrapping_mul(K);
                    mm >>= 1;
                    if mm == 0 {
                        break;
                    }
                }
                let s = ((h << 20 >> 45) << 1) as usize;
                slots[i] = s;
                let (a, z) = (t[s] as u64, t[s + 1] as u64);
                let ww = w + if a == 0 || z == 0 { BOOST } else { 0 };
                n0 += a << ww;
                n1 += z << ww;
            }
            let p0 = ((n0 * 4096 / (n0 + n1)).max(1).min(4095)) as u32;
            let bound = (range >> 12) * p0;
            let bit;
            if code < bound {
                range = bound;
                bit = 0usize;
            } else {
                code -= bound;
                range -= bound;
                bit = 1usize;
            }
            while range < (1 << 24) {
                let b = if ipos < inp.len() { inp[ipos] } else { 0 };
                ipos += 1;
                code = (code << 8) | b as u32;
                range <<= 8;
            }
            for i in 0..MASKS.len() {
                let s = slots[i];
                t[s + bit] = t[s + bit].wrapping_add(1);
                let o = s + 1 - bit;
                t[o] = (t[o] + 1) / 2;
            }
            ctx = ctx * 2 + bit as u64;
            byte = byte * 2 + bit as u8;
        }
        // SAFETY: j < len, within the decompressed kernel's area.
        unsafe { *TARGET.add(j) = byte };
    }
    // SAFETY: the kernel is fully written; make the CPU see it and run it.
    unsafe { asm!("fence.i", "jr {0}", in(reg) TARGET, options(noreturn)) };
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}
