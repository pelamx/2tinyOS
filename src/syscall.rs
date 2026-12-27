//! System calls: number in a7, arguments in a0 to a3, result in a0. Negative results are errors.

use crate::fs::{Error, MAX_SIZE, NAME_SIZE};
use crate::trap::Frame;
use crate::{keyboard, storage, task};

// Numbers match user/sys.rs.
const EXIT: usize = 0;
const WRITE: usize = 1;
const SLEEP: usize = 2;
const READ_KEY: usize = 3;
const READ_FILE: usize = 4;
const WRITE_FILE: usize = 5;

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
        WRITE => task::print_user(a0, a1).map(|()| 0).ok_or(Error::BadAddress),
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
        READ_FILE => read_file(a0, a1, a2, a3),
        WRITE_FILE => write_file(a0, a1, a2, a3),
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

fn read_file(name: usize, name_len: usize, buf: usize, buf_len: usize) -> Result<usize, Error> {
    with_name(name, name_len, |name| {
        storage::with(|fs, file| {
            let size = fs.read(name, file)?;
            if size > buf_len {
                return Err(Error::TooBig);
            }
            task::copy_to_user(buf, &file[..size]).ok_or(Error::BadAddress)?;
            Ok(size)
        })
    })
}

fn write_file(name: usize, name_len: usize, data: usize, len: usize) -> Result<usize, Error> {
    if len > MAX_SIZE {
        return Err(Error::TooBig);
    }
    with_name(name, name_len, |name| {
        storage::with(|fs, file| {
            task::copy_from_user(data, &mut file[..len]).ok_or(Error::BadAddress)?;
            fs.write(name, &file[..len])?;
            Ok(0)
        })
    })
}

/// Copies a file name out of the program's memory.
fn with_name<R>(start: usize, len: usize, f: impl FnOnce(&[u8]) -> Result<R, Error>) -> Result<R, Error> {
    let mut name = [0; NAME_SIZE];
    let name = name.get_mut(..len).ok_or(Error::BadName)?;
    task::copy_from_user(start, name).ok_or(Error::BadAddress)?;
    f(name)
}
