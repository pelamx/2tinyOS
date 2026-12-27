//! The shell (task 0) and user programs, shared out over all cores and switched round-robin by the timer.

use core::arch::asm;
use core::ptr;

use crate::fs::NAME_SIZE;
use crate::mem::{self, AddressSpace};
use crate::trap::{self, Frame};
use crate::{print, sbi};

/// Never reached: a program takes at least 40 KB, so memory runs out first.
const MAX_TASKS: usize = 512;

/// Lives in a page of its own.
#[repr(C)] // frame first, because sscratch points to it
struct Task {
    frame: Frame,
    /// Zero-padded.
    name: [u8; NAME_SIZE],
    /// Only user programs have one.
    space: Option<AddressSpace>,
    wake_at: u64,
    cpu_time: u64,
    /// When it was last switched in.
    started: u64,
    /// A core is running it, so its memory must stay.
    running: bool,
    /// The scheduler frees it once it is not running.
    ended: bool,
}

impl Task {
    fn new() -> Option<&'static mut Task> {
        const { assert!(size_of::<Task>() <= mem::PAGE_SIZE) };
        // SAFETY: the page is big enough, and all zeros is a valid Task without a space.
        Some(unsafe { &mut *ptr::from_mut(mem::alloc()?).cast() })
    }

    fn free(&'static mut self) {
        self.space = None;
        // SAFETY: the page came from alloc, and nothing refers to the task any more.
        mem::free(unsafe { &mut *ptr::from_mut(self).cast() });
    }

    fn show_name(&self) {
        print!(self.name.split(|&byte| byte == 0).next().unwrap_or(b""));
    }
}

struct Table {
    /// Null marks a free slot.
    tasks: [*mut Task; MAX_TASKS],
    /// The program that was switched in last.
    turn: usize,
    /// The program that receives the keyboard.
    foreground: *mut Task,
}

static mut TABLE: Table =
    Table { tasks: [ptr::null_mut(); MAX_TASKS], turn: 0, foreground: ptr::null_mut() };

/// Calls must not be nested.
fn with_table<R>(f: impl FnOnce(&mut Table) -> R) -> R {
    // SAFETY: only the core that holds the kernel's lock gets here, and it is not interrupted.
    f(unsafe { &mut *&raw mut TABLE })
}

/// The task this core runs; null on a core that has not run any.
fn current() -> *mut Task {
    let task;
    // SAFETY: only reads a register.
    unsafe { asm!("csrr {}, sscratch", out(reg) task) };
    task
}

fn current_space() -> &'static mut Option<AddressSpace> {
    // SAFETY: callers are system calls, so there is a current task and only this core uses it.
    unsafe { &mut (*current()).space }
}

/// Makes a task for the running boot code and returns where to save its registers.
pub fn init() -> *mut Frame {
    let shell = Task::new().unwrap();
    shell.name[..5].copy_from_slice(b"kabuk");
    shell.running = true;
    with_table(|table| table.tasks[0] = shell);
    &raw mut shell.frame
}

/// Starts a loaded user program; returns None when memory is full.
pub fn spawn_user(name: &[u8], space: AddressSpace, entry: usize, args_len: usize) -> Option<usize> {
    let args = mem::USER_STACK_TOP - args_len;
    let frame = Frame::user(entry, args & !15, args, args_len); // stacks must be 16-byte aligned
    with_table(|table| {
        let id = table.tasks.iter().position(|task| task.is_null())?;
        let task = Task::new()?;
        task.frame = frame;
        task.name[..name.len()].copy_from_slice(name);
        task.space = Some(space);
        table.tasks[id] = task;
        Some(id)
    })
}

/// Stops any task except the shell; returns whether there was one. Its memory is free again once
/// is_alive says no, because another core may be running it.
pub fn kill(id: usize) -> bool {
    with_table(|table| match table.tasks.get(id) {
        Some(&task) if id != 0 && !task.is_null() => {
            // SAFETY: tasks in the table exist.
            unsafe { (*task).ended = true };
            true
        }
        _ => false,
    })
}

/// Marks the current task as ended. The caller must switch to another task next.
pub fn exit_current() {
    // SAFETY: called only while handling the current task's trap.
    unsafe { (*current()).ended = true };
}

pub fn is_alive(id: usize) -> bool {
    with_table(|table| !table.tasks[id].is_null())
}

pub fn set_foreground(id: Option<usize>) {
    with_table(|table| table.foreground = id.map_or(ptr::null_mut(), |id| table.tasks[id]));
}

pub fn is_foreground() -> bool {
    with_table(|table| table.foreground == current())
}

/// Copies from the current program's memory; None if it may not read some of it.
pub fn copy_from_user(start: usize, data: &mut [u8]) -> Option<()> {
    let space = current_space().as_ref()?;
    for (i, byte) in data.iter_mut().enumerate() {
        *byte = space.read_byte(start.checked_add(i)?)?;
    }
    Some(())
}

/// Copies to the current program's memory; None if it may not write some of it.
pub fn copy_to_user(start: usize, data: &[u8]) -> Option<()> {
    current_space().as_mut()?.write(start, data)
}

/// Prints the current task's name on a new line.
pub fn show_current() {
    print!("\n");
    // SAFETY: called only while handling the current task's trap.
    unsafe { (*current()).show_name() };
}

/// Prints bytes from the current program's memory; None if it may not read some of them.
pub fn print_user(start: usize, len: usize) -> Option<()> {
    let space = current_space().as_ref()?;
    for addr in start..start.checked_add(len)? {
        sbi::put_byte(space.read_byte(addr)?);
    }
    Some(())
}

/// Marks the current task as asleep; it stops running at the next switch.
pub fn set_sleep(ms: u64) {
    // SAFETY: there is a current task, and only this core changes it.
    unsafe { (*current()).wake_at = trap::now().saturating_add(ms.saturating_mul(trap::TICKS_PER_MS)) };
}

pub fn sleep_ms(ms: u64) {
    set_sleep(ms);
    trap::yield_now();
}

/// Picks the next task for this core; called only on its trap stack, with the lock held.
pub fn schedule() -> *mut Frame {
    // SAFETY: a task stays in memory while it is marked as running.
    if let Some(task) = unsafe { current().as_mut() } {
        task.cpu_time += trap::now() - task.started;
        task.running = false;
    }
    loop {
        // Ended tasks are freed below, so this core must not use their page tables.
        mem::activate(None);
        let next = with_table(|table| {
            let now = trap::now();
            let turn = table.turn;
            let mut next = None;
            // The shell goes first, so it stays quick however many programs run. It mostly sleeps.
            for step in 0..=MAX_TASKS {
                let id = if step == 0 { 0 } else { (turn + step) % MAX_TASKS };
                // SAFETY: tasks in the table exist, and no other core uses one that is not running.
                let Some(task) = (unsafe { table.tasks[id].as_mut() }) else { continue };
                if task.running {
                    continue;
                }
                if task.ended {
                    table.tasks[id] = ptr::null_mut();
                    task.free();
                } else if next.is_none() && task.wake_at <= now {
                    if step > 0 {
                        table.turn = id;
                    }
                    task.running = true;
                    task.started = now;
                    next = Some(task);
                }
            }
            next
        });
        if let Some(task) = next {
            mem::activate(task.space.as_mut());
            return &raw mut task.frame;
        }
        trap::unlock();
        // Nothing to do. A pending timer ends wfi even with interrupts off.
        // SAFETY: only pauses the CPU.
        unsafe { asm!("wfi") };
        trap::schedule_tick();
        trap::lock();
    }
}

pub fn list() {
    with_table(|table| {
        for (id, &task) in table.tasks.iter().enumerate() {
            // SAFETY: tasks in the table exist. Another core only changes registers in the frame.
            if let Some(task) = unsafe { task.as_ref() } {
                print!(id, " ");
                task.show_name();
                print!("\t", (task.cpu_time / trap::TICKS_PER_MS) as usize, " ms işlemci\n");
            }
        }
    });
}
