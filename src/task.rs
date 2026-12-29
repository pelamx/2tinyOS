//! The shell (task 0) and user programs, shared out over all cores and switched round-robin by the timer.

use core::arch::asm;
use core::ptr;

use crate::fs::Name;
use crate::mem::{self, AddressSpace};
use crate::pipe::{self, Pipe};
use crate::trap::{self, Frame};
use crate::{print, sbi};

/// Lives in a page of its own.
#[repr(C)] // frame first, because sscratch points to it
struct Task {
    frame: Frame,
    /// The shell is 0. Numbers are not used again.
    id: usize,
    /// All tasks form a circle.
    next: *mut Task,
    name: Name,
    /// Where the program's paths start.
    folder: Name,
    /// Null without a pipe.
    input: *mut Pipe,
    output: *mut Pipe,
    /// Only user programs have one.
    space: Option<AddressSpace>,
    wake_at: u64,
    cpu_time: u64,
    /// When it was last switched in.
    started: u64,
    /// The number of the next network frame to read.
    next_frame: u16,
    /// A core is running it, so its memory must stay.
    running: bool,
    /// The core that runs it must free it.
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
        pipe::close(self.input, true, false);
        pipe::close(self.output, false, true);
        // SAFETY: the page came from alloc, and nothing refers to the task any more.
        mem::free(unsafe { &mut *ptr::from_mut(self).cast() });
    }

    fn show_name(&self) {
        print!(self.name.last());
    }
}

struct Table {
    shell: *mut Task,
    /// The program that was switched in last.
    turn: *mut Task,
    /// The program that receives the keyboard.
    foreground: *mut Task,
    last_id: usize,
}

static mut TABLE: Table =
    Table { shell: ptr::null_mut(), turn: ptr::null_mut(), foreground: ptr::null_mut(), last_id: 0 };

impl Table {
    /// Goes once around the circle from the task after `start` and returns the first that fits.
    fn find(&self, start: *mut Task, mut fits: impl FnMut(&mut Task) -> bool) -> Option<&'static mut Task> {
        let mut task = start;
        loop {
            // SAFETY: tasks in the circle exist, and only the core with the lock changes them.
            unsafe {
                task = (*task).next;
                if fits(&mut *task) {
                    return Some(&mut *task);
                }
            }
            if task == start {
                return None;
            }
        }
    }

    /// Takes a task that is not running out of the circle and frees it.
    fn remove(&mut self, task: &'static mut Task) {
        let this = ptr::from_mut(task);
        if let Some(before) = self.find(this, |other| other.next == this) {
            before.next = task.next;
            if self.turn == this {
                self.turn = before;
            }
        }
        task.free();
    }
}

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
    shell.name = Name::new(&Name::ROOT, b"kabuk").unwrap_or(Name::ROOT);
    shell.running = true;
    shell.next = shell;
    with_table(|table| {
        table.shell = shell;
        table.turn = shell;
    });
    &raw mut shell.frame
}

/// Starts a loaded user program, which then owns its ends of the pipes. None means full memory.
pub fn spawn_user(
    name: &Name,
    folder: &Name,
    (space, entry): (AddressSpace, usize),
    args_len: usize,
    (input, output): (*mut Pipe, *mut Pipe),
) -> Option<usize> {
    let args = mem::USER_END - args_len;
    let frame = Frame::user(entry, args & !15, args, args_len); // stacks must be 16-byte aligned
    with_table(|table| {
        let task = Task::new()?;
        table.last_id += 1;
        task.id = table.last_id;
        task.frame = frame;
        task.name = *name;
        task.folder = *folder;
        (task.input, task.output) = (input, output);
        task.space = Some(space);
        task.next = table.shell;
        let shell = table.shell;
        table.find(shell, |other| other.next == shell)?.next = task;
        Some(table.last_id)
    })
}

/// Stops any task except the shell; returns whether there was one. Its memory is free again once
/// is_alive says no, because another core may be running it.
pub fn kill(id: usize) -> bool {
    with_table(|table| {
        let task = table.find(table.shell, |task| task.id == id && id != 0);
        match task {
            Some(task) if task.running => task.ended = true,
            Some(task) => table.remove(task),
            None => return false,
        }
        true
    })
}

/// Marks the current task as ended. The caller must switch to another task next.
pub fn exit_current() {
    // SAFETY: called only while handling the current task's trap.
    unsafe { (*current()).ended = true };
}

pub fn is_alive(id: usize) -> bool {
    with_table(|table| table.find(table.shell, |task| task.id == id).is_some())
}

/// Gives the keyboard to a program; 0 gives it back to the shell.
pub fn set_foreground(id: usize) {
    with_table(|table| table.foreground = table.find(table.shell, |task| task.id == id).map_or(ptr::null_mut(), ptr::from_mut));
}

pub fn is_foreground() -> bool {
    with_table(|table| table.foreground == current())
}

/// Copies from the current program's memory; None if it may not read some of it.
pub fn copy_from_user(start: usize, data: &mut [u8]) -> Option<()> {
    let space = current_space().as_mut()?;
    for (i, byte) in data.iter_mut().enumerate() {
        *byte = space.read_byte(start.checked_add(i)?)?;
    }
    Some(())
}

/// Copies to the current program's memory; None if it may not write some of it.
pub fn copy_to_user(start: usize, data: &[u8]) -> Option<()> {
    current_space().as_mut()?.write(start, data)
}

/// Gives the current program memory at this address; returns whether that was possible.
pub fn add_memory(addr: usize) -> bool {
    addr >= mem::MEMORY_START && current_space().as_mut().is_some_and(|space| space.find(addr, mem::W).is_some())
}

/// The folder the current program was started in.
pub fn folder() -> &'static Name {
    // SAFETY: as in current_space.
    unsafe { &(*current()).folder }
}

/// The number of the next network frame the current program reads.
pub fn next_frame() -> &'static mut u16 {
    // SAFETY: as in current_space.
    unsafe { &mut (*current()).next_frame }
}

/// Prints the current task's name on a new line.
pub fn show_current() {
    print!("\n");
    // SAFETY: called only while handling the current task's trap.
    unsafe { (*current()).show_name() };
}

/// The current program's input and output pipes.
pub fn pipes() -> (Option<&'static mut Pipe>, Option<&'static mut Pipe>) {
    // SAFETY: as in current_space; a pipe exists as long as a task has one of its ends.
    unsafe { ((*current()).input.as_mut(), (*current()).output.as_mut()) }
}

/// Prints bytes from the current program's memory on the screen or into a pipe; None if it may not
/// read some of them.
pub fn print_user(start: usize, len: usize, pipe: Option<&mut Pipe>) -> Option<()> {
    let space = current_space().as_mut()?;
    let end = start.checked_add(len)?;
    match pipe {
        Some(pipe) => {
            for addr in start..end {
                if !pipe.put(space.read_byte(addr)?) {
                    break;
                }
            }
        }
        None => {
            for addr in start..end {
                sbi::put_byte(space.read_byte(addr)?);
            }
        }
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
// shortcut: looks at every sleeping task in turn; keep them apart when there are many thousands
pub fn schedule() -> *mut Frame {
    // SAFETY: a task stays in memory while it is marked as running.
    let mut previous = unsafe { current().as_mut() };
    loop {
        // Another core may free the previous task from now on, so stop using its page tables.
        mem::activate(None);
        let now = trap::now();
        if let Some(task) = previous.take() {
            task.cpu_time += now - task.started;
            task.running = false;
            if task.ended {
                with_table(|table| table.remove(task));
            }
        }
        let next = with_table(|table| {
            let ready = |task: &mut Task| !task.running && task.wake_at <= now;
            // SAFETY: the shell always exists.
            let shell = unsafe { &mut *table.shell };
            // The shell goes first, so it stays quick however many programs run. It mostly sleeps.
            if ready(shell) {
                return Some(shell);
            }
            let next = table.find(table.turn, ready)?;
            table.turn = next;
            Some(next)
        });
        if let Some(task) = next {
            task.running = true;
            task.started = now;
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
        // Start after the last task, which is before the shell.
        let last = table.find(table.shell, |task| task.next == table.shell).unwrap();
        table.find(last, |task| {
            print!(task.id, " ");
            task.show_name();
            print!("\t", (task.cpu_time / trap::TICKS_PER_MS) as usize, " ms işlemci\n");
            false
        });
    });
}
