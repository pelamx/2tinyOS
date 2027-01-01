//! System calls: number in a7, arguments in a0 to a3, result in a0. Negative results are errors.

use core::ptr;

use crate::fs::{ENTER, Error, NAME_SIZE, Name, READ};
use crate::trap::Frame;
use crate::pipe::Pipe;
use crate::{keyboard, mem, net, print, program, random, sbi, storage, task};

// Numbers match user/sys.rs.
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

/// Returns the registers to continue with.
pub fn handle(frame: *mut Frame) -> *mut Frame {
    // SAFETY: the trap entry passes the running task's saved registers.
    let reg = |i: usize| unsafe { (*frame).0[i] };
    let (a0, a1, a2, a3) = (reg(10), reg(11), reg(12), reg(13));
    if task::trace_is_full() {
        // Asks again later, like READ_KEY.
        task::set_sleep(1);
        return task::schedule();
    }
    let result = match reg(17) {
        EXIT => {
            task::exit_current(a0 as u8);
            return task::schedule();
        }
        // a2 is 0 for the output, 1 for the screen even if there is a pipe, 3 for messages, or the writer's
        // end of a pipe the program made.
        WRITE => match pipe(if a2 == 0 { 1 } else { a2 }).filter(|_| a2 != 1) {
            None if a2 > 3 => Err(Error::BadAddress),
            None => task::print_user(a0, a1, None).map(|()| a1).ok_or(Error::BadAddress),
            // Nobody will read it, so the program is done.
            Some(pipe) if pipe.readers == 0 => {
                task::exit_current(0);
                return task::schedule();
            }
            Some(pipe) if pipe.len >= pipe.limit => {
                // Asks again later, like READ_KEY.
                task::set_sleep(1);
                return task::schedule();
            }
            Some(pipe) => {
                let len = a1.min(pipe.limit - pipe.len);
                let result = task::print_user(a0, len, Some(&mut *pipe));
                if pipe.is_broken {
                    print!(Error::NoMemory.text(), "\n");
                    task::exit_current(task::KILLED);
                    return task::schedule();
                }
                result.map(|()| len).ok_or(Error::BadAddress)
            }
        },
        // a2 is 0 for the input or the reader's end of a pipe. Returns 0 at the end.
        READ_INPUT => match pipe(a2) {
            None => Err(Error::NotFound),
            Some(pipe) if pipe.len == 0 && pipe.writers > 0 => {
                task::set_sleep(1);
                return task::schedule();
            }
            Some(pipe) => {
                let len = a1.min(pipe.len);
                (0..len)
                    .try_for_each(|i| task::copy_to_user(a0.checked_add(i)?, &[pipe.take()?]))
                    .map(|()| len)
                    .ok_or(Error::BadAddress)
            }
        },
        PIPES => Ok(pipe(0).is_some() as usize | (pipe(1).is_some() as usize) << 1),
        // Returns the place of the reader's end; the writer's is the next one. 0 is no limit.
        PIPE => task::add_pipe(if a0 == 0 { usize::MAX } else { a0 }).ok_or(Error::NoMemory),
        CLOSE => {
            task::close_pipe(a0);
            Ok(0)
        }
        // a2 has a byte each for the ends for the input, the output and messages, and for the end that gets
        // a report of every system call; 0 is none.
        SPAWN => spawn(a0, a1, [a2 & 255, a2 >> 8 & 255, a2 >> 16 & 255, a2 >> 24 & 255], a3),
        // Returns the exit status.
        WAIT if task::is_alive(a0) => {
            task::set_sleep(1);
            return task::schedule();
        }
        WAIT => Ok(task::status(a0) as usize),
        FOREGROUND => {
            task::set_foreground(a0);
            Ok(0)
        }
        KILL => task::kill(a0).then_some(0).ok_or(Error::NotFound),
        CHANGE_FOLDER => path(a0, a1).and_then(|name| {
            storage::with(|fs| {
                fs.has_folder(&name)?.then_some(()).ok_or(Error::NoFolder)?;
                fs.check_folder(&name, ENTER)
            })?;
            *task::folder() = name;
            Ok(0)
        }),
        GET_FOLDER => {
            let name = task::folder().file();
            let fits = name.len() <= a1;
            fits.then(|| task::copy_to_user(a0, name)).flatten().map(|()| name.len()).ok_or(Error::BadAddress)
        }
        TASKS => {
            let (mut done, mut last) = (0, 0);
            loop {
                let Some((id, entry)) = task::next_entry(last) else { break Ok(done) };
                if done + entry.len() > a1 {
                    break Err(Error::TooBig);
                }
                if a0.checked_add(done).and_then(|to| task::copy_to_user(to, &entry)).is_none() {
                    break Err(Error::BadAddress);
                }
                done += entry.len();
                last = id;
            }
        }
        // Whose rights the program has and, in the upper half, who started it.
        GET_USERS => {
            let (user, real_user) = task::users();
            Ok(user as usize | (real_user as usize) << 32)
        }
        SET_USER => task::set_user(a0 as u32).then_some(0).ok_or(Error::Denied),
        START_SESSION => {
            task::start_session();
            Ok(0)
        }
        MEMORY => Ok(mem::free_kb()),
        SHUTDOWN => sbi::shutdown(),
        SLEEP => {
            finish(frame, 0);
            task::set_sleep(a0 as u64);
            return task::schedule();
        }
        READ_KEY if !task::is_foreground() => Err(Error::NotFound),
        // Only asks whether the key in a0 was pressed.
        READ_KEY if a0 != 0 => Ok(keyboard::skip_past(a0 as u8) as usize),
        READ_KEY => match keyboard::pop() {
            Some(byte) => Ok(byte as usize),
            None => {
                // The program counter stays on the ecall, so the program asks again when it wakes.
                task::set_sleep(1);
                return task::schedule();
            }
        },
        number @ (READ_FILE | WRITE_FILE | LIST..=RENAME | FILL | SAVE | SET_TIME | SET_RIGHTS) => file_call(number, a0, a1, a2, a3),
        number @ (SEND_FRAME | RECEIVE_FRAME | NET_ADDRESS) => net_call(number, a0, a1),
        TIME => Ok(mem::clock()),
        // Returns how many bytes it wrote, which can be fewer than asked for.
        RANDOM => random::read(a1, |data| task::copy_to_user(a0, data).map(|()| data.len()))
            .and_then(|len| len.ok_or(Error::BadAddress)),
        DISK_SIZE => storage::with(|fs| Ok(fs.size())),
        _ => Err(Error::NotFound),
    };
    finish(frame, result.map_or_else(|error| error.code(), |value| value as isize));
    frame
}

/// One of the program's ends of pipes.
fn pipe(place: usize) -> Option<&'static mut Pipe> {
    // SAFETY: a pipe exists as long as a task has one of its ends, and callers keep no reference.
    unsafe { task::pipe(place).as_mut() }
}

/// The program's memory at `start` has the name of the new one and its arguments, with zeros between.
fn spawn(start: usize, len: usize, pipes: [usize; 4], job: usize) -> Result<usize, Error> {
    // The stack for system calls is too small for this.
    let page = mem::alloc().ok_or(Error::NoMemory)?;
    // SAFETY: a page is that many bytes, and every value is valid for them.
    let bytes = unsafe { &mut *ptr::from_mut(page).cast::<[u8; mem::PAGE_SIZE]>() };
    let result = match bytes.get_mut(..len) {
        Some(bytes) => spawn_from(bytes, start, pipes, job),
        None => Err(Error::TooBig),
    };
    mem::free(page);
    result
}

fn spawn_from(buf: &mut [u8], start: usize, pipes: [usize; 4], job: usize) -> Result<usize, Error> {
    task::copy_from_user(start, buf).ok_or(Error::BadAddress)?;
    let end = buf.iter().position(|&byte| byte == 0).unwrap_or(buf.len());
    let args = buf.get(end + 1..).unwrap_or(&[]);
    #[cfg(feature = "selftest")]
    if &buf[..end] == b"crash" {
        crate::selftest::request(args);
        return Ok(0);
    }
    let mut ends = pipes.map(task::pipe);
    if pipes[3] == 0 {
        ends[3] = ptr::null_mut();
    }
    program::start(task::folder(), &buf[..end], args, ends, job)
}

/// Stores the result and moves past the ecall instruction.
fn finish(frame: *mut Frame, result: isize) {
    // SAFETY: as in handle; no other reference to the registers exists here.
    unsafe {
        task::trace(&(*frame).0, result);
        (*frame).0[0] += 4;
        (*frame).0[10] = result as usize;
    }
}

/// Receiving returns 0 when there is no frame.
fn net_call(number: usize, buf: usize, len: usize) -> Result<usize, Error> {
    let net = net::device()?;
    let result = match number {
        SEND_FRAME => net.send(len, |frame| task::copy_from_user(buf, frame)).map(|()| 0),
        RECEIVE_FRAME => net
            .receive(task::next_frame(), |frame| {
                let fits = frame.len() <= len;
                fits.then(|| task::copy_to_user(buf, frame))?.map(|()| frame.len())
            })
            .unwrap_or(Some(0)),
        _ => task::copy_to_user(buf, &net.address()).map(|()| 0),
    };
    result.ok_or(Error::BadAddress)
}

/// Reads a path from the program's memory.
fn path(start: usize, len: usize) -> Result<Name, Error> {
    let mut buf = [0; NAME_SIZE];
    let buf = buf.get_mut(..len).ok_or(Error::BadName)?;
    task::copy_from_user(start, buf).ok_or(Error::BadAddress)?;
    Name::new(task::folder(), buf)
}

/// Refuses to take away the folder the program is in, and usually the one that started it.
fn check_unused(name: &Name) -> Result<(), Error> {
    if task::folder().folder().starts_with(name.folder()) { Err(Error::InUse) } else { Ok(()) }
}

/// What a listing takes for each file: the name, padded with zeros, the size, the time and
/// the rights.
const LIST_ENTRY: usize = NAME_SIZE + 24;

/// Files move as a whole between the disk and the program's buffer.
fn file_call(number: usize, name: usize, name_len: usize, buf: usize, len: usize) -> Result<usize, Error> {
    let name = &path(name, name_len)?;
    storage::with(|fs| {
        match number {
            WRITE_FILE => {
                let copy = |offset, data: &mut [u8]| task::copy_from_user(buf.checked_add(offset)?, data);
                return fs.write(name, len, mem::clock(), copy).map(|()| 0);
            }
            LIST => {
                let mut done = 0;
                let mut result = Ok(());
                fs.list(name, |name, file, rights| {
                    let mut entry = [0; LIST_ENTRY];
                    entry[..name.len()].copy_from_slice(name);
                    entry[NAME_SIZE..][..8].copy_from_slice(&file.size.to_le_bytes());
                    entry[NAME_SIZE + 8..][..8].copy_from_slice(&file.time.to_le_bytes());
                    entry[NAME_SIZE + 16..][..4].copy_from_slice(&rights.owner.to_le_bytes());
                    entry[NAME_SIZE + 20..].copy_from_slice(&rights.mode.to_le_bytes());
                    if done + LIST_ENTRY > len {
                        result = Err(Error::TooBig);
                    } else if buf.checked_add(done).and_then(|to| task::copy_to_user(to, &entry)).is_none() {
                        result = Err(Error::BadAddress);
                    }
                    done += LIST_ENTRY;
                })?;
                return result.map(|()| done);
            }
            // buf is the place of a pipe's end. FILL copies the file into the pipe, SAVE the pipe to the file.
            FILL => {
                let pipe = pipe(buf).ok_or(Error::BadAddress)?;
                let file = fs.open(name, READ)?;
                let mut done = 0;
                while done < file.size {
                    let data = fs.data(file, done)?;
                    if !data.iter().all(|&byte| pipe.put(byte)) {
                        return Err(Error::NoMemory);
                    }
                    done += data.len();
                }
                return Ok(done);
            }
            SAVE => {
                let pipe = pipe(buf).ok_or(Error::BadAddress)?;
                let len = pipe.len;
                let take = |_, data: &mut [u8]| data.iter_mut().try_for_each(|byte| pipe.take().map(|next| *byte = next));
                return fs.write(name, len, mem::clock(), take).map(|()| 0);
            }
            SET_TIME => return fs.set_time(name, buf).map(|()| 0),
            // The biggest number keeps what it is.
            SET_RIGHTS => {
                let number = |value: usize| u32::try_from(value).ok();
                return fs.set_rights(name, number(buf), number(len)).map(|()| 0);
            }
            MAKE_FOLDER => return fs.make_folder(name, mem::clock()).map(|()| 0),
            // buf says what to remove: 0 a file, 1 an empty folder, 2 a folder with everything in it.
            REMOVE => {
                if buf == 0 {
                    return fs.remove(name).map(|()| 0);
                }
                check_unused(name)?;
                return fs.remove_folder(name, buf == 2).map(|()| 0);
            }
            RENAME => {
                check_unused(name)?;
                return fs.rename(name, &path(buf, len)?).map(|()| 0);
            }
            _ => {}
        }
        let file = fs.open(name, READ)?;
        if file.size > len {
            return Err(Error::TooBig);
        }
        let mut done = 0;
        while done < file.size {
            let data = fs.data(file, done)?;
            let to = buf.checked_add(done).ok_or(Error::BadAddress)?;
            task::copy_to_user(to, data).ok_or(Error::BadAddress)?;
            done += data.len();
        }
        Ok(file.size)
    })
}
