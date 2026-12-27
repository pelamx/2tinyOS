//! The shell (task 0) and user programs, switched round-robin by the timer.

use core::arch::asm;
use core::ptr;

use crate::fs::NAME_SIZE;
use crate::mem::{self, AddressSpace};
use crate::trap::{self, Frame};
use crate::{print, sbi};

/// Never reached: a program takes at least 40 KB, so memory runs out first.
const MAX_TASKS: usize = 512;

/// Lives in a page of its own.
struct Task {
    frame: Frame,
    /// Zero-padded.
    name: [u8; NAME_SIZE],
    /// Only user programs have one.
    space: Option<AddressSpace>,
    wake_at: u64,
    cpu_time: u64,
}

impl Task {
    fn new() -> Option<&'static mut Task> {
        const { assert!(size_of::<Task>() <= mem::PAGE_SIZE) };
        // SAFETY: the page is big enough, and all zeros is a valid Task without a space.
        Some(unsafe { &mut *ptr::from_mut(mem::alloc()?).cast() })
    }

    /// Must not run while the task's memory is active.
    fn end(&'static mut self) {
        self.space = None;
        // SAFETY: the page came from alloc, and nothing refers to the task any more.
        mem::free(unsafe { &mut *ptr::from_mut(self).cast() });
    }

    fn show_name(&self) {
        print!(self.name.split(|&byte| byte == 0).next().unwrap_or(b""));
    }
}

struct Table {
    tasks: [Option<&'static mut Task>; MAX_TASKS],
    current: usize,
    /// The program that ran last.
    turn: usize,
    /// The program that receives the keyboard.
    foreground: Option<usize>,
    /// When the current task was switched in.
    started: u64,
}

static mut TABLE: Table =
    Table { tasks: [const { None }; MAX_TASKS], current: 0, turn: 0, foreground: None, started: 0 };

impl Table {
    fn current(&mut self) -> &mut Task {
        self.tasks[self.current].as_mut().unwrap()
    }
}

/// Calls must not be nested.
fn with_table<R>(f: impl FnOnce(&mut Table) -> R) -> R {
    // SAFETY: there is one core, and kernel code is not interrupted.
    f(unsafe { &mut *&raw mut TABLE })
}

/// Turns the running boot code into task 0 and returns where to save its registers.
pub fn init() -> *mut Frame {
    with_table(|table| {
        let shell = table.tasks[0].insert(Task::new().unwrap());
        shell.name[..5].copy_from_slice(b"kabuk");
        &raw mut shell.frame
    })
}

/// Starts a loaded user program; returns None when memory is full.
pub fn spawn_user(name: &[u8], space: AddressSpace, entry: usize, args_len: usize) -> Option<usize> {
    let args = mem::USER_STACK_TOP - args_len;
    let frame = Frame::user(entry, args & !15, args, args_len); // stacks must be 16-byte aligned
    with_table(|table| {
        let id = table.tasks.iter().position(Option::is_none)?;
        let task = table.tasks[id].insert(Task::new()?);
        task.frame = frame;
        task.name[..name.len()].copy_from_slice(name);
        task.space = Some(space);
        Some(id)
    })
}

/// Stops any task except the shell; returns whether there was one.
pub fn kill(id: usize) -> bool {
    with_table(|table| match table.tasks.get_mut(id) {
        Some(slot) if id != 0 => slot.take().map(Task::end).is_some(),
        _ => false,
    })
}

/// Frees the current task's slot and memory. The caller must switch to another task next.
pub fn exit_current() {
    with_table(|table| {
        mem::activate(None);
        table.tasks[table.current].take().map(Task::end);
    });
}

pub fn is_alive(id: usize) -> bool {
    with_table(|table| table.tasks[id].is_some())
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
        let space = table.current().space.as_ref()?;
        for (i, byte) in data.iter_mut().enumerate() {
            *byte = space.read_byte(start.checked_add(i)?)?;
        }
        Some(())
    })
}

/// Copies to the current program's memory; None if it may not write some of it.
pub fn copy_to_user(start: usize, data: &[u8]) -> Option<()> {
    with_table(|table| table.current().space.as_mut()?.write(start, data))
}

/// Prints the current task's name on a new line.
pub fn show_current() {
    with_table(|table| {
        print!("\n");
        table.current().show_name();
    });
}

/// Prints bytes from the current program's memory; None if it may not read some of them.
pub fn print_user(start: usize, len: usize) -> Option<()> {
    with_table(|table| {
        let space = table.current().space.as_ref()?;
        for addr in start..start.checked_add(len)? {
            sbi::put_byte(space.read_byte(addr)?);
        }
        Some(())
    })
}

/// Marks the current task as asleep; it stops running at the next switch.
pub fn set_sleep(ms: u64) {
    let wake_at = trap::now().saturating_add(ms.saturating_mul(trap::TICKS_PER_MS));
    with_table(|table| table.current().wake_at = wake_at);
}

pub fn sleep_ms(ms: u64) {
    set_sleep(ms);
    trap::yield_now();
}

/// Picks the next task to run; called only from the trap handler.
pub fn schedule() -> *mut Frame {
    with_table(|table| {
        // The current task may just have ended.
        if let Some(task) = &mut table.tasks[table.current] {
            task.cpu_time += trap::now() - table.started;
        }
        loop {
            let now = trap::now();
            // The shell goes first, so it stays quick however many programs run. It mostly sleeps.
            for step in 0..=MAX_TASKS {
                let id = if step == 0 { 0 } else { (table.turn + step) % MAX_TASKS };
                if let Some(task) = &mut table.tasks[id]
                    && task.wake_at <= now
                {
                    if step > 0 {
                        table.turn = id;
                    }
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
            if let Some(task) = task {
                print!(id, " ");
                task.show_name();
                print!("\t", (task.cpu_time / trap::TICKS_PER_MS) as usize, " ms işlemci\n");
            }
        }
    });
}
