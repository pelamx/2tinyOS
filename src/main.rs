#![no_std]
#![no_main]

mod builtins;
mod console;
mod disk;
#[allow(dead_code)] // mkdisk and the user programs use the rest
mod fs;
mod keyboard;
mod mem;
mod net;
mod pipe;
mod program;
mod random;
mod sbi;
#[cfg(feature = "selftest")]
mod selftest;
mod storage;
mod syscall;
mod task;
mod trap;
mod virtio;

use core::arch::global_asm;
use core::panic::PanicInfo;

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
    "2:  call kmain",
);

#[unsafe(no_mangle)]
extern "C" fn kmain() -> ! {
    mem::init();
    trap::init();
    print!("\nMerhaba! Komutlar için help yaz.\n");
    if !storage::init() {
        print!(fs::Error::NoDisk.text(), "\n");
    }
    console::run()
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    if cfg!(debug_assertions) && let Some(location) = info.location() {
        print!("\n", location.file(), ":", location.line() as usize);
    }
    print!("\nçekirdek paniği\n");
    sbi::shutdown()
}
