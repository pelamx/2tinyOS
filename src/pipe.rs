//! Pipes carry the output of one program to the next, or between the shell and a file.

use core::ptr;

use crate::mem::{self, PAGE_SIZE};

const BLOCK_SIZE: usize = PAGE_SIZE - 8;

struct Block {
    next: *mut Block,
    data: [u8; BLOCK_SIZE],
}

/// Lives in a page of its own; the bytes are in a chain of blocks that grows as needed.
pub struct Pipe {
    first: *mut Block,
    last: *mut Block,
    /// Where the next byte is in the first block.
    start: usize,
    /// Where the next byte goes in the last block.
    end: usize,
    pub len: usize,
    /// Programs wait while there is more than this in the pipe.
    pub limit: usize,
    /// How many tasks can read from it and write to it.
    pub readers: usize,
    pub writers: usize,
    /// Something is missing, because memory was full.
    pub is_broken: bool,
}

/// None means full memory.
pub fn new(limit: usize) -> Option<&'static mut Pipe> {
    // SAFETY: a page is big enough, and all zeros is an empty pipe.
    let pipe: &mut Pipe = unsafe { &mut *ptr::from_mut(mem::alloc()?).cast() };
    (pipe.limit, pipe.readers, pipe.writers) = (limit, 1, 1);
    Some(pipe)
}

impl Pipe {
    /// Returns whether there was memory for the byte.
    pub fn put(&mut self, byte: u8) -> bool {
        // SAFETY: the blocks came from alloc and belong to this pipe.
        unsafe {
            if self.last.is_null() || self.end == BLOCK_SIZE {
                let Some(page) = mem::alloc() else {
                    self.is_broken = true;
                    return false;
                };
                let block: *mut Block = ptr::from_mut(page).cast();
                if self.last.is_null() {
                    self.first = block;
                } else {
                    (*self.last).next = block;
                }
                (self.last, self.end) = (block, 0);
            }
            (*self.last).data[self.end] = byte;
        }
        self.end += 1;
        self.len += 1;
        true
    }

    pub fn take(&mut self) -> Option<u8> {
        self.len = self.len.checked_sub(1)?;
        // SAFETY: as in put; the pipe is not empty, so there is a first block.
        let byte = unsafe { (*self.first).data[self.start] };
        self.start += 1;
        if self.start == BLOCK_SIZE {
            self.free_first();
        }
        Some(byte)
    }

    fn free_first(&mut self) {
        let block = self.first;
        // SAFETY: as in put; nothing refers to the block any more.
        unsafe {
            self.first = (*block).next;
            mem::free(&mut *block.cast());
        }
        self.start = 0;
        if self.first.is_null() {
            self.last = ptr::null_mut();
        }
    }
}

/// Gives an end of the pipe to one more task. Null is no pipe.
pub fn share(pipe: *mut Pipe, is_writer: bool) {
    // SAFETY: the caller has this end, so the pipe exists.
    if let Some(pipe) = unsafe { pipe.as_mut() } {
        *(if is_writer { &mut pipe.writers } else { &mut pipe.readers }) += 1;
    }
}

/// Closes one task's end. The pipe is freed with its last end. Null is no pipe.
pub fn close(pipe: *mut Pipe, is_writer: bool) {
    // SAFETY: whoever closes an end had it, so the pipe still exists.
    let Some(open) = (unsafe { pipe.as_mut() }) else { return };
    *(if is_writer { &mut open.writers } else { &mut open.readers }) -= 1;
    if open.readers == 0 && open.writers == 0 {
        while !open.first.is_null() {
            open.free_first();
        }
        // SAFETY: the page came from alloc, and all ends are gone.
        mem::free(unsafe { &mut *pipe.cast() });
    }
}
