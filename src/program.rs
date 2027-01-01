//! Starts user programs; the ELF loader.

use core::{mem, slice};

use crate::disk::Disk;
use crate::fs::{AS_OWNER, ENTER, Error, File, Fs, Name};
use crate::mem::{AddressSpace, MEMORY_START, PAGE_SIZE, W, X};
use crate::pipe::Pipe;
use crate::{storage, task};

/// Looks for the program in /bin and then in the folder, starts it and returns its number.
/// The last pipe is for the reports of its system calls.
pub fn start(folder: &Name, name: &[u8], args: &[u8], pipes: [*mut Pipe; 4], job: usize) -> Result<usize, Error> {
    let loaded = storage::with(|fs| {
        // A file in the folder must not take the place of a system program: it may be somebody else's.
        let bin = Name::new(folder, b"/bin")?;
        let mut path = Name::new(if name.contains(&b'/') { folder } else { &bin }, name)?;
        let file = match fs.open(&path, ENTER) {
            Err(Error::NotFound | Error::IsFolder) if !name.contains(&b'/') => {
                path = Name::new(folder, name)?;
                fs.open(&path, ENTER)
            }
            result => result,
        }?;
        let rights = fs.rights(&path)?;
        // Whoever watches a program must not see what only its owner may.
        let owner = (rights.mode & AS_OWNER != 0 && pipes[3].is_null()).then_some(rights.owner);
        Ok(load(fs, file, args).map(|program| (path, program, owner)))
    })?;
    loaded
        .and_then(|(path, program, owner)| task::spawn_user(&path, folder, program, args.len(), pipes, job, owner))
        .ok_or(Error::NotProgram)
}

#[repr(C)]
struct Header {
    magic: [u8; 4],
    unused1: [u8; 20],
    entry: usize,
    segments: usize,
    unused2: [u8; 14],
    segment_size: u16,
    segment_count: u16,
}

#[repr(C)]
struct Segment {
    kind: u32,
    flags: u32,
    offset: usize,
    start: usize,
    unused: usize,
    file_size: usize,
    size: usize,
}

const LOAD: u32 = 1;

/// Copies a program into a new address space and returns it with the entry address.
/// None means a malformed file or full memory.
fn load(fs: &mut Fs<Disk>, file: File, args: &[u8]) -> Option<(AddressSpace, usize)> {
    // SAFETY: every bit pattern is a valid Header.
    let header: Header = unsafe { read(fs, file, 0)? };
    if header.magic != *b"\x7fELF" {
        return None;
    }
    let mut space = AddressSpace::new(args)?;
    for i in 0..header.segment_count as usize {
        let offset = header.segments.checked_add(i * header.segment_size as usize)?;
        // SAFETY: every bit pattern is a valid Segment.
        let segment: Segment = unsafe { read(fs, file, offset)? };
        if segment.kind != LOAD {
            continue;
        }
        let end = segment.start.checked_add(segment.size)?;
        if segment.start % PAGE_SIZE != 0 || end > MEMORY_START || segment.file_size > segment.size {
            return None;
        }
        let executable = (segment.flags & 1) as u64 * X;
        let writable = (segment.flags >> 1 & 1) as u64 * W;
        for addr in (segment.start..end).step_by(PAGE_SIZE) {
            let page = space.add_page(addr, executable | writable)?;
            // Bytes past the file data stay zero, because new pages are zeroed.
            let done = addr - segment.start;
            let len = segment.file_size.saturating_sub(done).min(PAGE_SIZE);
            copy(fs, file, segment.offset.checked_add(done)?, &mut page[..len])?;
        }
    }
    Some((space, header.entry))
}

/// Reads a structure.
///
/// # Safety
/// Every bit pattern must be a valid T.
unsafe fn read<T>(fs: &mut Fs<Disk>, file: File, offset: usize) -> Option<T> {
    // SAFETY: the caller vouches for zeros and for the file's contents.
    unsafe {
        let mut value: T = mem::zeroed();
        copy(fs, file, offset, slice::from_raw_parts_mut((&raw mut value).cast(), size_of::<T>()))?;
        Some(value)
    }
}

/// Fills the buffer from the file; None if the file is too short.
fn copy(fs: &mut Fs<Disk>, file: File, mut offset: usize, mut buf: &mut [u8]) -> Option<()> {
    while !buf.is_empty() {
        let data = fs.data(file, offset).ok()?;
        let len = data.len().min(buf.len());
        if len == 0 {
            return None;
        }
        let (start, rest) = buf.split_at_mut(len);
        start.copy_from_slice(&data[..len]);
        buf = rest;
        offset += len;
    }
    Some(())
}
