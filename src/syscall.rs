//! System calls: number in a7, arguments in a0 to a3, result in a0. Negative results are errors.

use crate::fs::{Error, NAME_SIZE, Name};
use crate::trap::Frame;
use crate::{keyboard, mem, net, print, random, storage, task};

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

/// Returns the registers to continue with.
pub fn handle(frame: *mut Frame) -> *mut Frame {
    // SAFETY: the trap entry passes the running task's saved registers.
    let reg = |i: usize| unsafe { (*frame).0[i] };
    let (a0, a1, a2, a3) = (reg(10), reg(11), reg(12), reg(13));
    let result = match reg(17) {
        EXIT => {
            task::exit_current();
            return task::schedule();
        }
        // a2 is 1 for messages that belong on the screen even if there is a pipe.
        WRITE => match task::pipes().1.filter(|_| a2 == 0) {
            None => task::print_user(a0, a1, None).map(|()| a1).ok_or(Error::BadAddress),
            // Nobody will read it, so the program is done.
            Some(pipe) if !pipe.has_reader => {
                task::exit_current();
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
                    task::exit_current();
                    return task::schedule();
                }
                result.map(|()| len).ok_or(Error::BadAddress)
            }
        },
        // Returns 0 at the end of the input.
        READ_INPUT => match task::pipes().0 {
            None => Err(Error::NotFound),
            Some(pipe) if pipe.len == 0 && pipe.has_writer => {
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
        PIPES => Ok(task::pipes().0.is_some() as usize | (task::pipes().1.is_some() as usize) << 1),
        SLEEP => {
            finish(frame, 0);
            task::set_sleep(a0 as u64);
            return task::schedule();
        }
        READ_KEY if !task::is_foreground() => Err(Error::NotFound),
        READ_KEY => match keyboard::pop() {
            Some(byte) => Ok(byte as usize),
            None => {
                // The program counter stays on the ecall, so the program asks again when it wakes.
                task::set_sleep(1);
                return task::schedule();
            }
        },
        number @ (READ_FILE | WRITE_FILE | LIST..=RENAME) => file_call(number, a0, a1, a2, a3),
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

/// Stores the result and moves past the ecall instruction.
fn finish(frame: *mut Frame, result: isize) {
    // SAFETY: as in handle; no other reference to the registers exists here.
    unsafe {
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

/// Refuses to take away the folder the program and usually the shell are in.
fn check_unused(name: &Name) -> Result<(), Error> {
    if task::folder().folder().starts_with(name.folder()) { Err(Error::InUse) } else { Ok(()) }
}

/// What a listing takes for each file: the name, padded with zeros, and the size.
const LIST_ENTRY: usize = NAME_SIZE + 8;

/// Files move as a whole between the disk and the program's buffer.
fn file_call(number: usize, name: usize, name_len: usize, buf: usize, len: usize) -> Result<usize, Error> {
    let name = &path(name, name_len)?;
    storage::with(|fs| {
        match number {
            WRITE_FILE => {
                let copy = |offset, data: &mut [u8]| task::copy_from_user(buf.checked_add(offset)?, data);
                return fs.write(name, len, copy).map(|()| 0);
            }
            LIST => {
                let mut done = 0;
                let mut result = Ok(());
                fs.list(name, |name, size| {
                    let mut entry = [0; LIST_ENTRY];
                    entry[..name.len()].copy_from_slice(name);
                    entry[NAME_SIZE..].copy_from_slice(&size.to_le_bytes());
                    if done + LIST_ENTRY > len {
                        result = Err(Error::TooBig);
                    } else if buf.checked_add(done).and_then(|to| task::copy_to_user(to, &entry)).is_none() {
                        result = Err(Error::BadAddress);
                    }
                    done += LIST_ENTRY;
                })?;
                return result.map(|()| done);
            }
            MAKE_FOLDER => return fs.make_folder(name).map(|()| 0),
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
        let file = fs.open(name)?;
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
