//! System calls: number in a7, arguments in a0 to a3, result in a0. Negative results are errors.

use crate::fs::{Error, NAME_SIZE};
use crate::trap::Frame;
use crate::{keyboard, net, storage, task};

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
        number @ (READ_FILE | WRITE_FILE) => file_call(number == WRITE_FILE, a0, a1, a2, a3),
        number @ (SEND_FRAME | RECEIVE_FRAME | NET_ADDRESS) => net_call(number, a0, a1),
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

/// Moves a whole file between the disk and the program's buffer.
fn file_call(write: bool, name: usize, name_len: usize, buf: usize, len: usize) -> Result<usize, Error> {
    let mut name_buf = [0; NAME_SIZE];
    let name_buf = name_buf.get_mut(..name_len).ok_or(Error::BadName)?;
    task::copy_from_user(name, name_buf).ok_or(Error::BadAddress)?;
    storage::with(|fs| {
        if write {
            let copy = |offset, data: &mut [u8]| task::copy_from_user(buf.checked_add(offset)?, data);
            return fs.write(name_buf, len, copy).map(|()| 0);
        }
        let file = fs.open(name_buf)?;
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
