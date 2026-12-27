//! The shell (task 0) and user programs, switched round-robin by the timer.

use core::arch::asm;

use crate::fs::NAME_SIZE;
use crate::mem::{self, AddressSpace};
use crate::trap::{self, Frame};
use crate::{print, sbi};

const MAX_TASKS: usize = 8;

struct Task {
    frame: Frame,
    /// Zero-padded; empty marks a free slot.
    name: [u8; NAME_SIZE],
    /// Only user programs have one.
    space: Option<AddressSpace>,
    wake_at: u64,
    cpu_time: u64,
}

impl Task {
    fn is_free(&self) -> bool {
        self.name[0] == 0
    }

    /// Must not run while the task's memory is active.
    fn clear(&mut self) {
        self.space = None;
        self.name = [0; NAME_SIZE];
    }

    fn show_name(&self) {
        print!(self.name.split(|&byte| byte == 0).next().unwrap_or(b""));
    }
}

struct Table {
    tasks: [Task; MAX_TASKS],
    current: usize,
    /// The program that receives the keyboard.
    foreground: Option<usize>,
    /// When the current task was switched in.
    started: u64,
}

const EMPTY: Task = Task { frame: Frame::ZERO, name: [0; NAME_SIZE], space: None, wake_at: 0, cpu_time: 0 };

static mut TABLE: Table = Table { tasks: [EMPTY; MAX_TASKS], current: 0, foreground: None, started: 0 };

/// Calls must not be nested.
fn with_table<R>(f: impl FnOnce(&mut Table) -> R) -> R {
    // SAFETY: there is one core, and kernel code is not interrupted.
    f(unsafe { &mut *&raw mut TABLE })
}

/// Turns the running boot code into task 0 and returns where to save its registers.
pub fn init() -> *mut Frame {
    with_table(|table| {
        table.tasks[0].name[..5].copy_from_slice(b"kabuk");
        &raw mut table.tasks[0].frame
    })
}

/// Starts a loaded user program; returns None when the table is full.
pub fn spawn_user(name: &[u8], space: AddressSpace, entry: usize, args_len: usize) -> Option<usize> {
    let args = mem::USER_STACK_TOP - args_len;
    let frame = Frame::user(entry, args & !15, args, args_len); // stacks must be 16-byte aligned
    with_table(|table| {
        let id = table.tasks.iter().position(Task::is_free)?;
        let task = &mut table.tasks[id];
        task.frame = frame;
        task.name[..name.len()].copy_from_slice(name);
        task.space = Some(space);
        task.wake_at = 0;
        task.cpu_time = 0;
        Some(id)
    })
}

/// Stops any task except the shell; returns whether there was one.
pub fn kill(id: usize) -> bool {
    with_table(|table| match table.tasks.get_mut(id) {
        Some(task) if id != 0 && !task.is_free() => {
            task.clear();
            true
        }
        _ => false,
    })
}

/// Frees the current task's slot and memory. The caller must switch to another task next.
pub fn exit_current() {
    with_table(|table| {
        mem::activate(None);
        table.tasks[table.current].clear();
    });
}

pub fn is_alive(id: usize) -> bool {
    with_table(|table| !table.tasks[id].is_free())
}

pub fn set_foreground(id: Option<usize>) {
    with_table(|table| table.foreground = id);
}

pub fn is_foreground() -> bool {
    with_table(|table| table.foreground == Some(table.current))
}

/// Copies from the current program's memory; None if it may not read some of it.
pub fn copy_from_user(start: usize, data: &mut [u8]) -> Option<()> {
    with_table(|table| {
        let space = table.tasks[table.current].space.as_ref()?;
        for (i, byte) in data.iter_mut().enumerate() {
            *byte = space.read_byte(start.checked_add(i)?)?;
        }
        Some(())
    })
}

/// Copies to the current program's memory; None if it may not write some of it.
pub fn copy_to_user(start: usize, data: &[u8]) -> Option<()> {
    with_table(|table| table.tasks[table.current].space.as_mut()?.write(start, data))
}

/// Prints the current task's name on a new line.
pub fn show_current() {
    with_table(|table| {
        print!("\n");
        table.tasks[table.current].show_name();
    });
}

/// Prints bytes from the current program's memory; None if it may not read some of them.
pub fn print_user(start: usize, len: usize) -> Option<()> {
    with_table(|table| {
        let space = table.tasks[table.current].space.as_ref()?;
        for addr in start..start.checked_add(len)? {
            sbi::put_byte(space.read_byte(addr)?);
        }
        Some(())
    })
}

/// Marks the current task as asleep; it stops running at the next switch.
pub fn set_sleep(ms: u64) {
    let wake_at = trap::now().saturating_add(ms.saturating_mul(trap::TICKS_PER_MS));
    with_table(|table| table.tasks[table.current].wake_at = wake_at);
}

pub fn sleep_ms(ms: u64) {
    set_sleep(ms);
    trap::yield_now();
}

/// Picks the next task to run; called only from the trap handler.
pub fn schedule() -> *mut Frame {
    with_table(|table| {
        table.tasks[table.current].cpu_time += trap::now() - table.started;
        loop {
            let now = trap::now();
            for step in 1..=MAX_TASKS {
                let id = (table.current + step) % MAX_TASKS;
                let task = &mut table.tasks[id];
                if !task.is_free() && task.wake_at <= now {
                    table.current = id;
                    table.started = now;
                    mem::activate(task.space.as_mut());
                    return &raw mut task.frame;
                }
            }
            // Everyone sleeps. A pending timer ends wfi even with interrupts off.
            // SAFETY: only pauses the CPU.
            unsafe { asm!("wfi") };
            trap::schedule_tick();
        }
    })
}

pub fn list() {
    with_table(|table| {
        for (id, task) in table.tasks.iter().enumerate() {
            if !task.is_free() {
                print!(id, " ");
                task.show_name();
                print!("\t", (task.cpu_time / trap::TICKS_PER_MS) as usize, " ms işlemci\n");
            }
        }
    });
}
