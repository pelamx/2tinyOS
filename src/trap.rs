//! Exceptions, the timer interrupt and switching between saved register sets.

use core::arch::{asm, global_asm};
use core::ptr;
use core::sync::atomic::{AtomicUsize, Ordering};

use crate::sbi::Hex;
use crate::{mem, print, sbi, syscall, task};

const TIMER_INTERRUPT: usize = 1 << 63 | 5;
const SOFTWARE_INTERRUPT: usize = 1 << 63 | 1;
const USER_ECALL: usize = 8;

// sstatus bits
const INTERRUPTS_AFTER_RETURN: usize = 1 << 5;
const FROM_KERNEL: usize = 1 << 8;
const USER_64_BIT: usize = 2 << 32;

// shortcut: QEMU virt's clock rate; read it from the device tree when supporting other boards
pub const TICKS_PER_MS: u64 = 10_000;

/// A paused task's program counter (in slot 0), registers x1 to x31 and sstatus. The last slot is
/// the trap stack of the core that runs the task.
#[repr(C)]
pub struct Frame(pub [usize; 34]);

/// Held by the core that runs kernel code. The console is kernel code too: it holds the lock until it
/// sleeps, and a core that switches to it keeps the lock.
static LOCK: AtomicUsize = AtomicUsize::new(0);

pub fn lock() {
    while LOCK.swap(1, Ordering::Acquire) != 0 {}
}

pub fn unlock() {
    LOCK.store(0, Ordering::Release);
}

impl Frame {
    fn is_user(&self) -> bool {
        self.0[32] & FROM_KERNEL == 0
    }

    pub const ZERO: Frame = Frame([0; 34]);

    pub fn user(pc: usize, stack_top: usize, arg0: usize, arg1: usize) -> Frame {
        let mut frame = Frame::ZERO;
        frame.0[0] = pc;
        frame.0[2] = stack_top;
        frame.0[10] = arg0;
        frame.0[11] = arg1;
        frame.0[32] = INTERRUPTS_AFTER_RETURN | USER_64_BIT;
        frame
    }
}

// sscratch always points to the running task's Frame. The handler has its own stack, so a stack
// overflow can still be reported. It returns the Frame to continue with, maybe another task's.
// Float registers are not saved, so programs start with floats off and trap if they use them.
global_asm!(
    ".balign 4",
    "trap_entry:",
    // With sp as the base, each of these stores and loads fits in 2 bytes.
    "    csrrw sp, sscratch, sp",
    "    .irp r, 1,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31",
    "    sd x\\r, \\r*8(sp)",
    "    .endr",
    "    csrrw t0, sscratch, sp",
    "    sd t0, 2*8(sp)",
    "    csrr t0, sepc",
    "    sd t0, 0(sp)",
    "    csrr t0, sstatus",
    "    sd t0, 32*8(sp)",
    "    mv a0, sp",
    "    ld sp, 33*8(sp)",
    "    call handle_trap",
    "leave_trap:",
    "    sd sp, 33*8(a0)",
    "    mv sp, a0",
    "    csrw sscratch, sp",
    "    ld t0, 0(sp)",
    "    csrw sepc, t0",
    "    ld t0, 32*8(sp)",
    "    csrw sstatus, t0",
    "    .irp r, 1,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31",
    "    ld x\\r, \\r*8(sp)",
    "    .endr",
    "    ld sp, 2*8(sp)",
    "    sret",
    // The firmware starts the other cores here, with the two pages for their trap stack in a1.
    "hart_entry:",
    "    lui sp, 2",
    "    add sp, sp, a1",
    "    call hart_main",
    "    j leave_trap",
);

unsafe extern "C" {
    static __trap_stack_top: u8;
    fn hart_entry();
}

/// Starts multitasking on all cores.
pub fn init() {
    lock();
    let console = task::init();
    // SAFETY: nobody else uses the frame yet.
    unsafe { (*console).0[33] = (&raw const __trap_stack_top).addr() };
    init_core(console);
    for id in 0.. {
        // shortcut: assumes cores are numbered without gaps, as on QEMU; read the device tree otherwise
        let Some([stack, top]) = mem::alloc_stack() else { break };
        let error = sbi::start_core(id, hart_entry as *const () as usize, ptr::from_mut(stack).addr());
        if error != 0 {
            mem::free(stack);
            mem::free(top);
            if error != sbi::ALREADY_STARTED {
                break;
            }
        }
    }
}

fn init_core(current: *mut Frame) {
    schedule_tick();
    // SAFETY: trap_entry is 4-byte aligned and restores the interrupted code's registers.
    unsafe {
        asm!(
            "csrw sscratch, {current}",
            "la {tmp}, trap_entry",
            "csrw stvec, {tmp}",
            "csrs sie, {enabled}",
            current = in(reg) current,
            tmp = out(reg) _,
            enabled = in(reg) 1 << 5 | 1 << 1,
        );
    }
}

/// The other cores' main function; returns the first task to run.
#[unsafe(no_mangle)]
extern "C" fn hart_main() -> *mut Frame {
    lock();
    init_core(ptr::null_mut());
    unlock_for(task::schedule())
}

/// Gives up the lock unless the console runs next.
fn unlock_for(next: *mut Frame) -> *mut Frame {
    // SAFETY: schedule returns a task that only this core uses.
    if unsafe { (*next).is_user() } {
        unlock();
    }
    next
}

/// Lets other tasks run. This is the only place where the kernel itself can be interrupted, so
/// kernel data needs no locks.
pub fn yield_now() {
    // SAFETY: enabling interrupts takes the one just raised at once; handle_trap clears it.
    unsafe { asm!("csrsi sip, 2", "csrsi sstatus, 2", "csrci sstatus, 2") };
}

pub fn now() -> u64 {
    let ticks;
    // SAFETY: only reads the clock.
    unsafe { asm!("rdtime {}", out(reg) ticks) };
    ticks
}

pub fn schedule_tick() {
    sbi::set_timer(now() + 10 * TICKS_PER_MS);
}

#[unsafe(no_mangle)]
extern "C" fn handle_trap(frame: *mut Frame) -> *mut Frame {
    // SAFETY: trap_entry passes the interrupted task's saved registers.
    let from_user = unsafe { (*frame).is_user() };
    if from_user {
        lock();
    }
    unlock_for(handle(frame, from_user))
}

fn handle(frame: *mut Frame, from_user: bool) -> *mut Frame {
    let (cause, pc, value): (usize, usize, usize);
    // SAFETY: only reads the registers describing this trap.
    unsafe {
        asm!(
            "csrr {}, scause",
            "csrr {}, sepc",
            "csrr {}, stval",
            out(reg) cause,
            out(reg) pc,
            out(reg) value,
        );
    }
    if cause == TIMER_INTERRUPT {
        schedule_tick();
        return task::schedule();
    }
    if cause == SOFTWARE_INTERRUPT {
        // SAFETY: only acknowledges yield_now's interrupt.
        unsafe { asm!("csrci sip, 2") };
        return task::schedule();
    }
    if cause == USER_ECALL {
        return syscall::handle(frame);
    }
    if from_user && matches!(cause, 13 | 15) && task::add_memory(value) {
        // SAFETY: only makes the CPU notice the new page.
        unsafe { asm!("sfence.vma") };
        return frame;
    }
    let name = match cause {
        13 | 15 if !from_user && mem::is_stack_guard(value) => "yığın taşması",
        0 | 1 | 12 => "çalıştırma hatası",
        2 => "geçersiz komut",
        4 | 5 | 13 => "okuma hatası",
        6 | 7 | 15 => "yazma hatası",
        _ => "hata",
    };
    task::show_current();
    print!(" durdu: ", name, " (scause=", Hex(cause), ", komut=", Hex(pc), ", adres=", Hex(value), ")\n");
    if !from_user {
        sbi::shutdown();
    }
    task::exit_current(task::KILLED);
    task::schedule()
}
