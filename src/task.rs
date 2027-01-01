//! The console (task 0) and user programs, shared out over all cores and switched round-robin by the timer.

use core::arch::asm;
use core::ptr;

use crate::fs::{NAME_SIZE, Name};
use crate::mem::{self, AddressSpace};
use crate::pipe::{self, Pipe};
use crate::trap::{self, Frame};
use crate::{print, sbi};

/// How many ends of pipes a program can have; even.
const MAX_PIPES: usize = 32;

/// The exit status of a program after Ctrl-C.
const INTERRUPTED: u8 = 130;
/// The exit status of a program that something else stopped, or that crashed.
pub const KILLED: u8 = 137;

/// Lives in a page of its own.
#[repr(C)] // frame first, because sscratch points to it
struct Task {
    frame: Frame,
    /// The console is 0. Numbers are not used again.
    id: usize,
    /// Programs that Ctrl-C stops together have the number of their first one. The shell has 0.
    job: usize,
    /// The job that a shell belonged to before it started its own session.
    outer: usize,
    /// Whose rights the program has, and who started it. They differ only for programs like su.
    user: u32,
    real_user: u32,
    /// All tasks form a circle.
    next: *mut Task,
    name: Name,
    /// Where the program's paths start.
    folder: Name,
    /// The input, the output and what the program opened itself. Null without a pipe. Even places are
    /// for reading, odd ones for writing.
    pipes: [*mut Pipe; MAX_PIPES],
    /// The writer's end that gets a report of every system call, or null.
    trace: *mut Pipe,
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
        self.pipes.iter().enumerate().for_each(|(i, &pipe)| pipe::close(pipe, i % 2 == 1));
        pipe::close(self.trace, true);
        // SAFETY: the page came from alloc, and nothing refers to the task any more.
        mem::free(unsafe { &mut *ptr::from_mut(self).cast() });
    }

}

struct Table {
    console: *mut Task,
    /// The program that was switched in last.
    turn: *mut Task,
    /// The program that receives the keyboard.
    foreground: *mut Task,
    /// The job that Ctrl-C stops; 0 for none.
    job: usize,
    last_id: usize,
    /// How the last programs ended, at their numbers modulo the length.
    // shortcut: a program that waits too long gets the status of a newer one; keep them per parent then
    statuses: [u8; 256],
}

static mut TABLE: Table = Table {
    console: ptr::null_mut(),
    turn: ptr::null_mut(),
    foreground: ptr::null_mut(),
    job: 0,
    last_id: 0,
    statuses: [0; 256],
};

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
        if self.foreground == this {
            self.foreground = ptr::null_mut();
            if task.outer != 0 {
                self.job = task.outer;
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
    let console = Task::new().unwrap();
    console.name = Name::new(&Name::ROOT, "çekirdek".as_bytes()).unwrap_or(Name::ROOT);
    console.running = true;
    console.next = console;
    with_table(|table| {
        table.console = console;
        table.turn = console;
    });
    &raw mut console.frame
}

/// Starts a loaded user program. It shares the pipes. `job` is 0 for a new job, but what belongs to
/// a job already starts everything in it. With an owner it gets that user's rights.
/// None means full memory.
pub fn spawn_user(
    name: &Name,
    folder: &Name,
    (space, entry): (AddressSpace, usize),
    args_len: usize,
    pipes: [*mut Pipe; 4],
    job: usize,
    owner: Option<u32>,
) -> Option<usize> {
    let args = mem::USER_END - args_len;
    let frame = Frame::user(entry, args & !15, args, args_len); // stacks must be 16-byte aligned
    with_table(|table| {
        let task = Task::new()?;
        // A number that is not taken yet would let the program into a job that somebody else starts later.
        let job = if job > table.last_id { 0 } else { job };
        table.last_id += 1;
        let id = table.last_id;
        task.id = id;
        // SAFETY: there is a current task, and only this core changes it.
        let own_job = unsafe { (*current()).job };
        task.job = [own_job, job, id].into_iter().find(|&job| job != 0).unwrap_or(0);
        let (user, real_user) = users();
        (task.user, task.real_user) = (owner.unwrap_or(user), real_user);
        task.frame = frame;
        task.name = *name;
        task.folder = *folder;
        let [pipes @ .., trace] = pipes;
        // Writers' ends have odd places, so 2 stays empty.
        for (place, pipe) in [0, 1, 3].into_iter().zip(pipes) {
            pipe::share(pipe, place != 0);
            task.pipes[place] = pipe;
        }
        pipe::share(trace, true);
        task.trace = trace;
        task.space = Some(space);
        task.next = table.console;
        let console = table.console;
        table.find(console, |other| other.next == console)?.next = task;
        Some(id)
    })
}

/// Whose rights the current program has, and who started it.
pub fn users() -> (u32, u32) {
    // SAFETY: there is a current task, and only this core changes it.
    unsafe { ((*current()).user, (*current()).real_user) }
}

/// Gives the current program and what it starts the rights of a user; returns whether it may do that.
pub fn set_user(new: u32) -> bool {
    let (user, real_user) = users();
    let may = user == 0 || new == real_user;
    if may {
        // SAFETY: as in users.
        unsafe { ((*current()).user, (*current()).real_user) = (new, new) };
    }
    may
}

/// Ctrl-C no longer stops the current program, only what it starts, if it has the keyboard.
pub fn start_session() {
    with_table(|table| {
        // SAFETY: there is a current task, and only this core uses the reference.
        let task = unsafe { &mut *current() };
        if table.foreground == current() && task.job != 0 {
            (task.outer, task.job, table.job) = (task.job, 0, 0);
        }
    });
}

/// Makes a new program the shell: it gets the keyboard, and Ctrl-C does not stop it.
pub fn set_shell(id: usize) {
    with_table(|table| {
        if let Some(task) = table.find(table.console, |task| task.id == id) {
            task.job = 0;
            table.foreground = task;
            table.job = 0;
        }
    });
}

/// Stops the programs that fit; returns whether there was one. Their memory is free again once
/// is_alive says no, because another core may be running them.
fn stop(status: u8, fits: impl Fn(&Task) -> bool) -> bool {
    let mut found = false;
    while with_table(|table| {
        let task = table.find(table.console, |task| task.id != 0 && !task.ended && fits(task));
        if let Some(task) = task {
            table.statuses[task.id % 256] = status;
            if task.running {
                task.ended = true;
            } else {
                table.remove(task);
            }
            return true;
        }
        false
    }) {
        found = true;
    }
    found
}

/// Stops a program and the job that started with it, if they are the user's.
pub fn kill(id: usize) -> bool {
    let (user, _) = users();
    id != 0 && stop(KILLED, |task| (task.id == id || task.job == id) && (user == 0 || user == task.real_user))
}

/// Stops all shells, so that nothing from an earlier session can take the keyboard from a new login.
pub fn end_sessions() {
    stop(KILLED, |task| task.job == 0);
}

/// Stops what the shell is waiting for. False means the shell itself has the keyboard.
pub fn interrupt() -> bool {
    let job = with_table(|table| table.job);
    job != 0 && stop(INTERRUPTED, |task| task.job == job)
}

/// Marks the current task as ended. The caller must switch to another task next.
pub fn exit_current(status: u8) {
    // SAFETY: called only while handling the current task's trap.
    let task = unsafe { &mut *current() };
    task.ended = true;
    with_table(|table| table.statuses[task.id % 256] = status);
}

pub fn is_alive(id: usize) -> bool {
    with_table(|table| table.find(table.console, |task| task.id == id).is_some())
}

/// How a program ended.
pub fn status(id: usize) -> u8 {
    with_table(|table| table.statuses[id % 256])
}

/// Gives the keyboard and Ctrl-C to a program, or with 0 back to the current one. Does nothing for
/// programs in the background.
pub fn set_foreground(id: usize) {
    with_table(|table| {
        // SAFETY: there is a current task.
        let (own_id, own_job, ended) = unsafe { ((*current()).id, (*current()).job, (*current()).ended) };
        if ended || own_job != 0 && own_job != table.job {
            return;
        }
        let id = if id == 0 { own_id } else { id };
        if let Some(task) = table.find(table.console, |task| task.id == id) {
            table.job = task.job;
            table.foreground = task;
        }
    });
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

/// Where the current program's paths start.
pub fn folder() -> &'static mut Name {
    // SAFETY: as in current_space.
    unsafe { &mut (*current()).folder }
}

/// The number of the next network frame the current program reads.
pub fn next_frame() -> &'static mut u16 {
    // SAFETY: as in current_space.
    unsafe { &mut (*current()).next_frame }
}

/// Prints the current task's name on a new line.
pub fn show_current() {
    // SAFETY: called only while handling the current task's trap.
    print!("\n", unsafe { (*current()).name.last() });
}

/// One of the current program's ends of pipes; null if there is none.
pub fn pipe(place: usize) -> *mut Pipe {
    // SAFETY: as in current_space.
    unsafe { (*current()).pipes.get(place).copied().unwrap_or(ptr::null_mut()) }
}

/// Makes a pipe and returns the place of the reader's end; the writer's comes after it.
pub fn add_pipe(limit: usize) -> Option<usize> {
    // SAFETY: as in current_space.
    let pipes = unsafe { &mut (*current()).pipes };
    let place = (4..MAX_PIPES).step_by(2).find(|&i| pipes[i].is_null() && pipes[i + 1].is_null())?;
    let pipe = ptr::from_mut(pipe::new(limit)?);
    (pipes[place], pipes[place + 1]) = (pipe, pipe);
    Some(place)
}

pub fn close_pipe(place: usize) {
    // SAFETY: as in current_space.
    if let Some(pipe) = unsafe { (*current()).pipes.get_mut(place) } {
        pipe::close(core::mem::replace(pipe, ptr::null_mut()), place % 2 == 1);
    }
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

/// Where the current program's system calls are reported; None if nobody reads it.
fn trace_pipe() -> Option<&'static mut Pipe> {
    // SAFETY: as in current_space; the task has this end, so the pipe exists.
    unsafe { (*current()).trace.as_mut() }.filter(|pipe| pipe.readers > 0 && !pipe.is_broken)
}

/// Whether the current program must wait until somebody has read the reports of its system calls.
pub fn trace_is_full() -> bool {
    trace_pipe().is_some_and(|pipe| pipe.len >= pipe.limit)
}

/// Reports a system call: its number, arguments and result, and the start of what the first and the
/// second pair of arguments point to, with zeros where there is nothing.
pub fn trace(registers: &[usize], result: isize) {
    let Some(pipe) = trace_pipe() else { return };
    let args = &registers[10..14];
    for value in [registers[17], args[0], args[1], args[2], args[3], result as usize] {
        value.to_le_bytes().into_iter().for_each(|byte| _ = pipe.put(byte));
    }
    for pair in args.chunks(2) {
        for i in 0..NAME_SIZE {
            let addr = pair[0].checked_add(i).filter(|_| i < pair[1]);
            let byte = addr.and_then(|addr| current_space().as_mut()?.read_byte(addr));
            pipe.put(byte.unwrap_or(0));
        }
    }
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
            // SAFETY: the console always exists.
            let console = unsafe { &mut *table.console };
            // The console goes first, so Ctrl-C works however many programs run. It mostly sleeps.
            if ready(console) {
                return Some(console);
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

/// What the list has for each program: its number, its processor time in ms, its user and its name
/// padded with zeros.
pub const LIST_ENTRY: usize = 24 + NAME_SIZE;

/// The program with the lowest number above `last`, and its entry in the list.
pub fn next_entry(last: usize) -> Option<(usize, [u8; LIST_ENTRY])> {
    with_table(|table| {
        // The numbers grow around the circle.
        let task = table.find(table.console, |task| task.id > last)?;
        let mut entry = [0; LIST_ENTRY];
        entry[..8].copy_from_slice(&task.id.to_le_bytes());
        entry[8..16].copy_from_slice(&(task.cpu_time / trap::TICKS_PER_MS).to_le_bytes());
        let name = task.name.last();
        entry[16..20].copy_from_slice(&task.user.to_le_bytes());
        entry[24..24 + name.len()].copy_from_slice(name);
        Some((task.id, entry))
    })
}
