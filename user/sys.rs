//! What every user program needs: startup, system calls and printing.
#![allow(dead_code)]

pub extern crate alloc;

use alloc::string::String;
use alloc::vec::Vec;
use core::arch::asm;
use core::fmt;
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};

#[path = "../src/fs.rs"]
pub mod fs;
use fs::Error;

// Numbers match src/syscall.rs in the kernel.
const EXIT: usize = 0;
const WRITE: usize = 1;
const SLEEP: usize = 2;
const READ_KEY: usize = 3;
const READ_FILE: usize = 4;
const WRITE_FILE: usize = 5;
const SEND_FRAME: usize = 6;
const RECEIVE_FRAME: usize = 7;
const NET_ADDRESS: usize = 8;
const LIST: usize = 9;
const MAKE_FOLDER: usize = 10;
const REMOVE: usize = 11;
const RENAME: usize = 12;
const TIME: usize = 13;
const DISK_SIZE: usize = 14;
const READ_INPUT: usize = 15;
const PIPES: usize = 16;
const RANDOM: usize = 17;
const PIPE: usize = 18;
const CLOSE: usize = 19;
const SPAWN: usize = 20;
const WAIT: usize = 21;
const FOREGROUND: usize = 22;
const KILL: usize = 23;
const FILL: usize = 24;
const SAVE: usize = 25;
const CHANGE_FOLDER: usize = 26;
const GET_FOLDER: usize = 27;
const TASKS: usize = 28;
const MEMORY: usize = 29;
const SHUTDOWN: usize = 30;
const SET_TIME: usize = 31;
const SET_RIGHTS: usize = 32;
const GET_USERS: usize = 33;
const SET_USER: usize = 34;
const START_SESSION: usize = 35;

fn syscall(number: usize, args: [usize; 4]) -> Result<usize, Error> {
    let ret: isize;
    // SAFETY: the kernel changes no register except a0, and memory only where the caller allows it.
    unsafe {
        asm!(
            "ecall",
            inlateout("a0") args[0] => ret,
            in("a1") args[1],
            in("a2") args[2],
            in("a3") args[3],
            in("a7") number,
        );
    }
    if ret < 0 { Err(Error::from_code(ret)) } else { Ok(ret as usize) }
}

/// What the shell gets to see as $?; 0 means that everything went well.
static STATUS: AtomicUsize = AtomicUsize::new(0);

pub fn set_status(status: usize) {
    STATUS.store(status, Relaxed);
}

pub fn exit() -> ! {
    let _ = syscall(EXIT, [STATUS.load(Relaxed), 0, 0, 0]);
    unreachable!()
}

/// Prints on the screen or into a pipe.
pub fn write(bytes: &[u8]) -> Result<(), Error> {
    write_to(OUTPUT, bytes)
}

/// The ends of pipes that a program starts with. Without a pipe they are the keyboard and the screen.
pub const INPUT: usize = 0;
pub const OUTPUT: usize = 1;

/// Prints into the writer's end of a pipe.
pub fn write_to(pipe: usize, mut bytes: &[u8]) -> Result<(), Error> {
    let place = if pipe == OUTPUT { 0 } else { pipe };
    while !bytes.is_empty() {
        // A full pipe takes only a part.
        let done = syscall(WRITE, [bytes.as_ptr().addr(), bytes.len(), place, 0])?;
        bytes = &bytes[done..];
    }
    Ok(())
}

/// Prints a message: on the screen even if the output goes into a pipe, unless messages have their own.
pub fn write_message(bytes: &[u8]) -> Result<(), Error> {
    if STATUS.load(Relaxed) == 0 {
        set_status(1);
    }
    write_to(messages(), bytes)
}

/// Where messages go; at the start the end of a pipe that came with the program, or else the screen.
static MESSAGES: AtomicUsize = AtomicUsize::new(3);

pub fn messages() -> usize {
    MESSAGES.load(Relaxed)
}

/// Sends the messages of this program, and of those it starts from now on, to an end of a pipe.
pub fn set_messages(pipe: usize) {
    MESSAGES.store(pipe, Relaxed);
}

/// Prints on the screen even if there is a pipe.
pub fn write_screen(bytes: &[u8]) -> Result<(), Error> {
    syscall(WRITE, [bytes.as_ptr().addr(), bytes.len(), 1, 0]).map(|_| ())
}

/// Whether the input comes from a pipe.
pub fn has_input() -> bool {
    syscall(PIPES, [0; 4]).is_ok_and(|pipes| pipes & 1 != 0)
}

/// Whether the output goes into a pipe.
pub fn has_output() -> bool {
    syscall(PIPES, [0; 4]).is_ok_and(|pipes| pipes & 2 != 0)
}

/// Reads what is in a pipe, at most as much as fits; 0 bytes at its end.
pub fn read_from(pipe: usize, buf: &mut [u8]) -> Result<usize, Error> {
    syscall(READ_INPUT, [buf.as_mut_ptr().addr(), buf.len(), pipe, 0])
}

/// Makes a pipe and returns the reader's end and the writer's. Writers wait while it has more than
/// `limit` bytes; 0 is no limit.
pub fn make_pipe(limit: usize) -> Result<(usize, usize), Error> {
    syscall(PIPE, [limit, 0, 0, 0]).map(|place| (place, place + 1))
}

/// Closes an end of a pipe that this program made.
pub fn close(pipe: usize) {
    if pipe > OUTPUT {
        let _ = syscall(CLOSE, [pipe, 0, 0, 0]);
    }
}

/// Puts a whole file into a pipe.
pub fn fill(pipe: usize, name: &str) -> Result<(), Error> {
    syscall(FILL, [name.as_ptr().addr(), name.len(), pipe, 0]).map(|_| ())
}

/// Writes everything that is in a pipe to a file.
pub fn save(pipe: usize, name: &str) -> Result<(), Error> {
    syscall(SAVE, [name.as_ptr().addr(), name.len(), pipe, 0]).map(|_| ())
}

/// Starts a program and returns its number. Ctrl-C stops all programs of a job; 0 makes a new one with
/// the program's number.
pub fn spawn(words: &[String], input: usize, output: usize, job: usize) -> Result<usize, Error> {
    let line = words.join("\0");
    syscall(SPAWN, [line.as_ptr().addr(), line.len(), messages() << 16 | output << 8 | input, job])
}

/// Like spawn, but a report of every system call goes into `trace`, the writer's end of a pipe. Programs
/// like su do not get their owner's rights then.
pub fn spawn_traced(words: &[String], trace: usize) -> Result<usize, Error> {
    let line = words.join("\0");
    let pipes = trace << 24 | messages() << 16 | OUTPUT << 8 | INPUT;
    syscall(SPAWN, [line.as_ptr().addr(), line.len(), pipes, 0])
}

/// The exit status of a program after Ctrl-C. From 128 on, it did not end by itself.
pub const INTERRUPTED: usize = 130;

/// Waits until a program has ended and returns its exit status.
pub fn wait(id: usize) -> usize {
    syscall(WAIT, [id, 0, 0, 0]).unwrap_or(1)
}

/// Gives a program the keyboard and its job Ctrl-C; 0 takes them back.
pub fn set_foreground(id: usize) {
    let _ = syscall(FOREGROUND, [id, 0, 0, 0]);
}

/// Stops a program and the job that started with it.
pub fn kill(id: usize) -> Result<(), Error> {
    syscall(KILL, [id, 0, 0, 0]).map(|_| ())
}

/// The full path of the folder this program is in.
pub fn folder() -> String {
    let mut name = [0; fs::NAME_SIZE];
    let len = syscall(GET_FOLDER, [name.as_mut_ptr().addr(), name.len(), 0, 0]).unwrap_or(0);
    alloc::format!("/{}", String::from_utf8_lossy(&name[..len]))
}

pub fn change_folder(name: &str) -> Result<(), Error> {
    syscall(CHANGE_FOLDER, [name.as_ptr().addr(), name.len(), 0, 0]).map(|_| ())
}

/// A running program.
pub struct Task {
    pub id: usize,
    pub cpu_ms: usize,
    pub user: u32,
    pub name: String,
}

pub fn tasks() -> Result<Vec<Task>, Error> {
    let data = read_growing(|buf| syscall(TASKS, [buf.as_mut_ptr().addr(), buf.len(), 0, 0]))?;
    let number = |bytes: &[u8]| bytes.try_into().map_or(0, usize::from_le_bytes);
    let tasks = data.chunks_exact(24 + fs::NAME_SIZE).map(|entry| Task {
        id: number(&entry[..8]),
        cpu_ms: number(&entry[8..16]),
        user: number(&entry[16..24]) as u32,
        name: padded(&entry[24..]),
    });
    Ok(tasks.collect())
}

/// How much memory is free, in KB.
pub fn free_memory() -> usize {
    syscall(MEMORY, [0; 4]).unwrap_or(0)
}

pub fn shutdown() {
    let _ = syscall(SHUTDOWN, [0; 4]);
}

/// Tries bigger buffers until everything fits.
fn read_growing(read: impl Fn(&mut [u8]) -> Result<usize, Error>) -> Result<Vec<u8>, Error> {
    let mut data = alloc::vec![0; 4096];
    loop {
        match read(&mut data) {
            Err(Error::TooBig) => {
                let len = data.len() * 4;
                data = alloc::vec![0; len];
            }
            Err(error) => return Err(error),
            Ok(len) => {
                data.truncate(len);
                return Ok(data);
            }
        }
    }
}

/// Reads a file into memory that can be given back, for programs that run for long.
pub fn read_vec(name: &str) -> Result<Vec<u8>, Error> {
    read_growing(|buf| read_file(name, buf))
}

/// A name with zeros after it.
fn padded(name: &[u8]) -> String {
    String::from_utf8_lossy(name.split(|&byte| byte == 0).next().unwrap_or(b"")).into()
}

/// Reads the input until it ends or is enough.
pub fn read_input(mut is_enough: impl FnMut(&[u8]) -> bool) -> Result<&'static [u8], Error> {
    let start = heap::TOP.load(Relaxed);
    // SAFETY: as in read.
    let free = unsafe { core::slice::from_raw_parts_mut(start as *mut u8, heap::END - start) };
    let mut size = 0;
    loop {
        let rest = &mut free[size..];
        let len = syscall(READ_INPUT, [rest.as_mut_ptr().addr(), rest.len(), 0, 0])?;
        size += len;
        if len == 0 || is_enough(&free[..size]) {
            break;
        }
    }
    heap::TOP.store((start + size).next_multiple_of(4096), Relaxed);
    Ok(&free[..size])
}

/// A huge zeroed buffer. Each part takes real memory only once it is touched.
/// There is only one, so a second call panics.
pub fn memory() -> &'static mut [u8] {
    static TAKEN: AtomicBool = AtomicBool::new(false);
    assert!(!TAKEN.swap(true, Relaxed));
    // SAFETY: the kernel adds memory from this address on by itself; the stack is far above.
    unsafe { core::slice::from_raw_parts_mut(0x30_0000_0000 as *mut u8, 32 << 30) }
}

pub fn sleep_ms(ms: usize) {
    let _ = syscall(SLEEP, [ms, 0, 0, 0]);
}

/// Whether this key was pressed already. Keys after it stay for read_key.
pub fn was_pressed(key: u8) -> bool {
    syscall(READ_KEY, [key as usize, 0, 0, 0]) == Ok(1)
}

/// Waits for a key. None means this program runs in the background and gets no keys.
pub fn read_key() -> Option<u8> {
    syscall(READ_KEY, [0; 4]).ok().map(|byte| byte as u8)
}

/// Fills the start of `buf` and returns the file's size.
pub fn read_file(name: &str, buf: &mut [u8]) -> Result<usize, Error> {
    syscall(READ_FILE, [name.as_ptr().addr(), name.len(), buf.as_mut_ptr().addr(), buf.len()])
}

/// Reads a whole file, or ends the program with a message.
pub fn load(name: &str) -> &'static [u8] {
    try_load(name).unwrap_or_else(|| exit())
}

/// Reads a whole file, or prints why that is not possible.
pub fn try_load(name: &str) -> Option<&'static [u8]> {
    read(name).map_err(|error| complain(name, error)).ok()
}

pub fn complain(name: &str, error: Error) {
    crate::eprintln!("{name}: {}", error.text());
}

/// Reads a whole file to the end of the heap. The name - means the input.
// shortcut: the file stays in memory until the program ends; matters for more files than fit in the RAM
pub fn read(name: &str) -> Result<&'static [u8], Error> {
    if name == "-" && has_input() {
        return read_input(|_| false);
    }
    let start = heap::TOP.load(Relaxed);
    // SAFETY: nothing above the top is in use, and moving the top keeps the file's part.
    let free = unsafe { core::slice::from_raw_parts_mut(start as *mut u8, heap::END - start) };
    let size = read_file(name, free)?;
    heap::TOP.store((start + size).next_multiple_of(4096), Relaxed);
    Ok(&free[..size])
}

/// The lines without their ends.
pub fn lines(data: &[u8]) -> impl DoubleEndedIterator<Item = &[u8]> {
    data.split_inclusive(|&byte| byte == b'\n').map(|line| line.strip_suffix(b"\n").unwrap_or(line))
}

/// Passes a file on to `f`, or what comes from a pipe part by part as it arrives, and shows after each part
/// what `f` has printed. `f` returns whether to go on. False means it could not be read, after a message.
pub fn each_part(name: &str, out: &mut Out, mut f: impl FnMut(&mut Out, &[u8]) -> bool) -> bool {
    if name != "-" || !has_input() {
        let data = try_load(name);
        data.is_some_and(|data| {
            f(out, data);
            true
        })
    } else {
        let mut part = alloc::vec![0; 16 << 10];
        loop {
            match read_from(INPUT, &mut part) {
                Ok(0) => return true,
                Ok(len) => {
                    let goes_on = f(out, &part[..len]);
                    out.flush();
                    if !goes_on {
                        return true;
                    }
                }
                Err(error) => {
                    complain(name, error);
                    return false;
                }
            }
        }
    }
}

/// Like each_part, but line by line, without their ends.
pub fn each_line(name: &str, out: &mut Out, mut f: impl FnMut(&mut Out, &[u8]) -> bool) -> bool {
    // The start of a line whose end has not arrived yet.
    let mut start = Vec::new();
    let mut goes_on = true;
    let is_read = each_part(name, out, |out, mut part| {
        while goes_on && let Some(end) = part.iter().position(|&byte| byte == b'\n') {
            goes_on = if start.is_empty() {
                f(out, &part[..end])
            } else {
                start.extend_from_slice(&part[..end]);
                let goes_on = f(out, &start);
                start.clear();
                goes_on
            };
            part = &part[end + 1..];
        }
        if goes_on {
            start.extend_from_slice(part);
        }
        goes_on
    });
    if goes_on && !start.is_empty() {
        f(out, &start);
    }
    is_read
}

/// Something in a folder. The name starts in that folder; a folder's ends with a slash.
pub struct Entry {
    pub name: String,
    pub size: usize,
    /// When it last changed, in the same form as time(). For a folder, when it was made.
    pub time: usize,
    pub rights: fs::Rights,
}

/// Everything in a folder and the folders inside it, sorted by name.
pub fn list(folder: &str) -> Result<Vec<Entry>, Error> {
    const SIZE: usize = fs::NAME_SIZE + 24;
    let number = |bytes: &[u8]| bytes.try_into().map_or(0, usize::from_le_bytes);
    let data = read_growing(|buf| {
        syscall(LIST, [folder.as_ptr().addr(), folder.len(), buf.as_mut_ptr().addr(), buf.len()])
    })?;
    let entries = data.chunks_exact(SIZE).map(|entry| {
        let (name, rest) = entry.split_at(fs::NAME_SIZE);
        let half = |bytes: &[u8]| bytes.try_into().map_or(0, u32::from_le_bytes);
        let rights = fs::Rights { owner: half(&rest[16..20]), mode: half(&rest[20..]) };
        Entry { name: padded(name), size: number(&rest[..8]), time: number(&rest[8..16]), rights }
    });
    let mut entries: Vec<Entry> = entries.collect();
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(entries)
}

pub fn is_folder(name: &str) -> bool {
    read_file(name, &mut []) == Err(Error::IsFolder)
}

pub fn is_readable(name: &str) -> bool {
    matches!(read_file(name, &mut []), Ok(_) | Err(Error::TooBig))
}

pub fn exists(name: &str) -> bool {
    read_file(name, &mut []) != Err(Error::NotFound)
}

/// Splits a path into its folder and the name in it.
pub fn split_path(path: &str) -> (&str, &str) {
    let path = path.trim_end_matches('/');
    match path.rsplit_once('/') {
        Some(("", name)) => ("/", name),
        Some(parts) => parts,
        None => (".", path),
    }
}

pub fn join(folder: &str, name: &str) -> String {
    alloc::format!("{}/{name}", folder.trim_end_matches('/'))
}

/// The files among the names, and every file in the folders among them if that is asked for.
pub fn walk(names: &[String], into_folders: bool) -> Vec<String> {
    let mut files = Vec::new();
    for name in names {
        match list(name) {
            Ok(entries) if into_folders => {
                files.extend(entries.iter().filter(|e| !e.name.ends_with('/')).map(|e| join(name, &e.name)));
            }
            _ => files.push(name.clone()),
        }
    }
    files
}

/// The names, and with `all` also everything in those that are folders.
pub fn with_inside(names: &[String], all: bool) -> Vec<String> {
    let mut paths = Vec::new();
    for name in names {
        if all && is_folder(name) {
            let entries = list(name).unwrap_or_default();
            paths.extend(entries.iter().map(|entry| join(name, entry.name.trim_end_matches('/'))));
        }
        // The folder comes last: without its rights the rest may be out of reach.
        paths.push(name.clone());
    }
    paths
}

/// A mode as in rwxr-xr-x.
pub fn mode_text(mode: u32) -> String {
    let letter = |i: u32| match (mode >> (8 - i) & 1, i) {
        (_, 2) if mode & fs::AS_OWNER != 0 => 's',
        (0, _) => '-',
        _ => ['r', 'w', 'x'][i as usize % 3],
    };
    (0..9).map(letter).collect()
}

pub fn make_folder(name: &str) -> Result<(), Error> {
    syscall(MAKE_FOLDER, [name.as_ptr().addr(), name.len(), 0, 0]).map(|_| ())
}

pub fn remove_file(name: &str) -> Result<(), Error> {
    syscall(REMOVE, [name.as_ptr().addr(), name.len(), 0, 0]).map(|_| ())
}

/// Removes a folder; one that is not empty only if `all` is set.
pub fn remove_folder(name: &str, all: bool) -> Result<(), Error> {
    syscall(REMOVE, [name.as_ptr().addr(), name.len(), 1 + all as usize, 0]).map(|_| ())
}

/// Renames a file or folder, or moves it into `new` if that is a folder.
pub fn rename(old: &str, new: &str) -> Result<(), Error> {
    syscall(RENAME, [old.as_ptr().addr(), old.len(), new.as_ptr().addr(), new.len()]).map(|_| ())
}

/// A size as 512, 1.5K or 20M.
pub fn human(size: usize) -> String {
    let mut tenths = size * 10;
    for unit in ["", "K", "M", "G"] {
        if tenths < 10240 || unit == "G" {
            let has_fraction = !unit.is_empty() && tenths < 100;
            let fraction = if has_fraction { alloc::format!(".{}", tenths % 10) } else { String::new() };
            return alloc::format!("{}{fraction}{unit}", tenths / 10);
        }
        tenths = tenths.div_ceil(1024);
    }
    unreachable!()
}

/// The arguments; the shell has already taken care of quotes. They arrive with zeros between them.
pub fn words(args: &str) -> Vec<String> {
    // shortcut: a single empty argument looks like none; send a count too when that matters
    if args.is_empty() { Vec::new() } else { args.split('\0').map(String::from).collect() }
}

/// The arguments, taken apart like most Unix programs do.
pub struct Options {
    found: Vec<(char, String)>,
    /// Everything that is not an option.
    pub names: Vec<String>,
    usage: &'static str,
}

impl Options {
    /// `allowed` has the letters; a colon after one means that a value follows. A # allows -5 for -n 5.
    /// A < at the start means that the last file may be missing if there is a pipe to read instead.
    /// Ends the program with `usage` if something else is there or there are too few names.
    pub fn new(args: &str, allowed: &str, least_names: usize, usage: &'static str) -> Options {
        let mut options = Options { found: Vec::new(), names: Vec::new(), usage };
        let mut words = words(args).into_iter();
        while let Some(word) = words.next() {
            let is_number = word.strip_prefix('-').is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()));
            match word.strip_prefix('-') {
                Some("-") => {
                    options.names.extend(words.by_ref());
                }
                Some("-help") => options.fail(),
                Some(number) if is_number && allowed.contains('#') => options.found.push(('n', number.into())),
                Some(letters) if !letters.is_empty() && !is_number => {
                    for (i, letter) in letters.char_indices() {
                        let place = allowed.find(letter).filter(|_| !":#<".contains(letter));
                        let Some(place) = place else {
                            crate::eprintln!("bilinmeyen seçenek: -{letter}");
                            options.fail()
                        };
                        if !allowed[place + letter.len_utf8()..].starts_with(':') {
                            options.found.push((letter, String::new()));
                            continue;
                        }
                        let rest = &letters[i + letter.len_utf8()..];
                        let value = if rest.is_empty() { words.next() } else { Some(rest.into()) };
                        let Some(value) = value else { options.fail() };
                        options.found.push((letter, value));
                        break;
                    }
                }
                _ => options.names.push(word),
            }
        }
        if options.names.len() < least_names && allowed.starts_with('<') && has_input() {
            options.names.push("-".into());
        }
        if options.names.len() < least_names {
            options.fail();
        }
        options
    }

    pub fn fail(&self) -> ! {
        crate::eprintln!("kullanım: {}", self.usage);
        exit()
    }

    pub fn has(&self, letter: char) -> bool {
        self.found.iter().any(|(found, _)| *found == letter)
    }

    /// The last value given for the option.
    pub fn value(&self, letter: char) -> Option<&str> {
        self.found.iter().rfind(|(found, _)| *found == letter).map(|(_, value)| value.as_str())
    }

    /// Ends the program if the value is not a number.
    pub fn number(&self, letter: char) -> Option<usize> {
        self.value(letter).map(|value| value.parse().unwrap_or_else(|_| self.fail()))
    }

    /// The names and contents of the files that can be read.
    pub fn files(&self) -> impl Iterator<Item = (&str, &'static [u8])> {
        self.names.iter().filter_map(|name| Some((name.as_str(), try_load(name)?)))
    }
}

/// Collects output, because many small writes are slow.
#[derive(Default)]
pub struct Out(Vec<u8>);

impl Out {
    pub fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
        if self.0.len() >= 4096 {
            self.flush();
        }
    }

    pub fn line(&mut self, line: &[u8]) {
        self.put(line);
        self.put(b"\n");
    }

    pub fn flush(&mut self) {
        let _ = write(&self.0);
        self.0.clear();
    }
}

impl fmt::Write for Out {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        self.put(s.as_bytes());
        Ok(())
    }
}

impl Drop for Out {
    fn drop(&mut self) {
        self.flush();
    }
}

/// Memory for Vec and String. Every block's size is a power of two; freed ones wait in a list per size.
mod heap {
    use core::alloc::{GlobalAlloc, Layout};
    use core::ptr;
    use core::sync::atomic::{AtomicPtr, AtomicUsize, Ordering::Relaxed};

    /// Above memory(), and with room for the stack above it.
    pub const END: usize = 0x3f_0000_0000;
    /// Everything from here on is unused. A program has one thread, so nothing here needs a lock.
    pub static TOP: AtomicUsize = AtomicUsize::new(0x38_0000_0000);
    static FREE: [AtomicPtr<u8>; 64] = [const { AtomicPtr::new(ptr::null_mut()) }; 64];

    struct Heap;

    #[global_allocator]
    static HEAP: Heap = Heap;

    fn block_size(layout: Layout) -> usize {
        layout.size().max(layout.align()).max(16).next_power_of_two()
    }

    // SAFETY: a block is given out once until it is freed, and is aligned to its size up to a page.
    unsafe impl GlobalAlloc for Heap {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            let size = block_size(layout);
            let list = &FREE[size.trailing_zeros() as usize];
            let first = list.load(Relaxed);
            if !first.is_null() {
                // SAFETY: a freed block starts with the address of the next one.
                list.store(unsafe { first.cast::<*mut u8>().read() }, Relaxed);
                return first;
            }
            let start = TOP.load(Relaxed).next_multiple_of(size.min(4096));
            if size > END - start {
                return ptr::null_mut();
            }
            TOP.store(start + size, Relaxed);
            start as *mut u8
        }

        unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
            let list = &FREE[block_size(layout).trailing_zeros() as usize];
            // SAFETY: the block is at least 16 bytes long and no longer in use.
            unsafe { block.cast::<*mut u8>().write(list.load(Relaxed)) };
            list.store(block, Relaxed);
        }

        unsafe fn realloc(&self, block: *mut u8, layout: Layout, size: usize) -> *mut u8 {
            // SAFETY: the caller keeps the rules of realloc.
            unsafe {
                let new = Layout::from_size_align_unchecked(size, layout.align());
                if block_size(new) == block_size(layout) {
                    return block;
                }
                let moved = self.alloc(new);
                if !moved.is_null() {
                    ptr::copy_nonoverlapping(block, moved, size.min(layout.size()));
                    self.dealloc(block, layout);
                }
                moved
            }
        }
    }
}

pub fn write_file(name: &str, data: &[u8]) -> Result<(), Error> {
    syscall(WRITE_FILE, [name.as_ptr().addr(), name.len(), data.as_ptr().addr(), data.len()]).map(|_| ())
}

/// The date and time in seconds since 1970, in the time zone of the computer QEMU runs on.
pub fn time() -> Option<usize> {
    syscall(TIME, [0; 4]).ok()
}

/// Changes when a file or folder was last changed.
pub fn set_time(name: &str, time: usize) -> Result<(), Error> {
    syscall(SET_TIME, [name.as_ptr().addr(), name.len(), time, 0]).map(|_| ())
}

/// Changes who may use a file or folder; None keeps the owner or the mode.
pub fn set_rights(name: &str, owner: Option<u32>, mode: Option<u32>) -> Result<(), Error> {
    let number = |value: Option<u32>| value.map_or(usize::MAX, |value| value as usize);
    syscall(SET_RIGHTS, [name.as_ptr().addr(), name.len(), number(owner), number(mode)]).map(|_| ())
}

/// The number of the user whose rights this program has, and of the one who started it.
pub fn users() -> (u32, u32) {
    let users = syscall(GET_USERS, [0; 4]).unwrap_or(0);
    (users as u32, (users >> 32) as u32)
}

/// Gives this program and what it starts the rights of a user. Only user 0 may do that.
pub fn set_user(user: u32) -> Result<(), Error> {
    syscall(SET_USER, [user as usize, 0, 0, 0]).map(|_| ())
}

/// From now on Ctrl-C arrives as a key and does not stop this program.
pub fn start_session() {
    let _ = syscall(START_SESSION, [0; 4]);
}

/// What the list says about a file or folder.
pub fn entry(name: &str) -> Option<Entry> {
    // The folder's own list does not have the folder, so look in the one around it.
    let path = if name.starts_with('/') { name.into() } else { join(&folder(), name) };
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => drop(parts.pop()),
            _ => parts.push(part),
        }
    }
    let Some(last) = parts.pop() else { return Some(Entry { name: "/".into(), size: 0, time: 0, rights: fs::Rights { owner: 0, mode: 0o755 } }) };
    let folder = alloc::format!("/{}", parts.join("/"));
    list(&folder).ok()?.into_iter().find(|entry| entry.name.trim_end_matches('/') == last)
}

/// How long the system has been running.
pub fn uptime_ms() -> usize {
    let ticks: usize;
    // SAFETY: only reads the clock, which has 10 MHz on QEMU.
    unsafe { asm!("rdtime {}", out(reg) ticks) };
    ticks / 10_000
}

/// The size of the disk in bytes.
pub fn disk_size() -> Result<usize, Error> {
    syscall(DISK_SIZE, [0; 4])
}

/// Fills `buf` with random numbers that nobody can guess.
pub fn random(mut buf: &mut [u8]) -> Result<(), Error> {
    while !buf.is_empty() {
        let done = syscall(RANDOM, [buf.as_mut_ptr().addr(), buf.len(), 0, 0])?;
        buf = &mut buf[done..];
    }
    Ok(())
}

/// The network card's hardware address.
pub fn net_address() -> Result<[u8; 6], Error> {
    let mut address = [0; 6];
    syscall(NET_ADDRESS, [address.as_mut_ptr().addr(), 0, 0, 0])?;
    Ok(address)
}

/// Sends an Ethernet frame of at most 1514 bytes.
pub fn send_frame(frame: &[u8]) -> Result<(), Error> {
    syscall(SEND_FRAME, [frame.as_ptr().addr(), frame.len(), 0, 0]).map(|_| ())
}

/// Copies the oldest received frame into `buf` and returns its size, or 0 at once if there is none.
pub fn receive_frame(buf: &mut [u8; 1514]) -> Result<usize, Error> {
    syscall(RECEIVE_FRAME, [buf.as_mut_ptr().addr(), buf.len(), 0, 0])
}

/// Collects a whole print! before writing it, so other tasks' text cannot get in between.
pub struct Line {
    pub bytes: [u8; 256],
    pub len: usize,
}

impl Line {
    pub fn flush(&mut self) {
        let _ = write(&self.bytes[..self.len]);
        self.len = 0;
    }
}

impl fmt::Write for Line {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        for &byte in s.as_bytes() {
            if self.len == self.bytes.len() {
                self.flush();
            }
            self.bytes[self.len] = byte;
            self.len += 1;
        }
        Ok(())
    }
}

#[macro_export]
macro_rules! print {
    ($($arg:tt)*) => {{
        use core::fmt::Write;
        let mut line = $crate::sys::Line { bytes: [0; 256], len: 0 };
        let _ = write!(line, $($arg)*);
        line.flush();
    }};
}

#[macro_export]
macro_rules! println {
    () => { $crate::print!("\n") };
    ($($arg:tt)*) => { $crate::print!("{}\n", format_args!($($arg)*)) };
}

/// For messages about errors, which must not end up in a pipe.
#[macro_export]
macro_rules! eprintln {
    ($($arg:tt)*) => {{
        let _ = $crate::sys::write_message($crate::sys::alloc::format!("{}\n", format_args!($($arg)*)).as_bytes());
    }};
}

/// Prints what a backslash and the characters after it stand for, as in printf and echo -e.
pub fn escape(rest: &mut core::iter::Peekable<core::str::Chars>, out: &mut Out) {
    match rest.next() {
        Some('n') => out.put(b"\n"),
        Some('t') => out.put(b"\t"),
        Some('r') => out.put(b"\r"),
        Some('a') => out.put(b"\x07"),
        Some('e') => out.put(b"\x1b"),
        Some(digit @ '0'..='7') => {
            let mut value = digit as u32 - '0' as u32;
            for _ in 0..2 {
                let Some(digit) = rest.next_if(|c| ('0'..='7').contains(c)) else { break };
                value = value * 8 + digit as u32 - '0' as u32;
            }
            out.put(&[value as u8]);
        }
        Some(c) => out.put(c.encode_utf8(&mut [0; 4]).as_bytes()),
        None => out.put(b"\\"),
    }
}

#[unsafe(no_mangle)]
extern "C" fn _start(args: *const u8, len: usize) -> ! {
    // SAFETY: the kernel puts the arguments on the stack above the first frame.
    let args = unsafe { core::slice::from_raw_parts(args, len) };
    crate::main(str::from_utf8(args).unwrap_or(""));
    exit()
}

#[panic_handler]
fn panic(_info: &core::panic::PanicInfo) -> ! {
    let _ = write_message("program çöktü\n".as_bytes());
    exit()
}
