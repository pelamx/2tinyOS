//! The ELF loader for user programs.

use core::arch::asm;

use crate::mem::{AddressSpace, PAGE_SIZE, USER_STACK_BOTTOM, W, X};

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
pub fn load(elf: &[u8], args: &[u8]) -> Option<(AddressSpace, usize)> {
    // SAFETY: every bit pattern is a valid Header.
    let header: Header = unsafe { read(elf, 0)? };
    if header.magic != *b"\x7fELF" {
        return None;
    }
    let mut space = AddressSpace::new(args)?;
    for i in 0..header.segment_count as usize {
        let offset = header.segments.checked_add(i * header.segment_size as usize)?;
        // SAFETY: every bit pattern is a valid Segment.
        let segment: Segment = unsafe { read(elf, offset)? };
        if segment.kind != LOAD {
            continue;
        }
        let data = elf.get(segment.offset..)?.get(..segment.file_size)?;
        let end = segment.start.checked_add(segment.size)?;
        if segment.start % PAGE_SIZE != 0 || end > USER_STACK_BOTTOM || data.len() > segment.size {
            return None;
        }
        let executable = (segment.flags & 1) as u64 * X;
        let writable = (segment.flags >> 1 & 1) as u64 * W;
        // Bytes past the file data stay zero, because new pages are zeroed.
        let mut chunks = data.chunks(PAGE_SIZE);
        for addr in (segment.start..end).step_by(PAGE_SIZE) {
            let page = space.add_page(addr, executable | writable)?;
            if let Some(chunk) = chunks.next() {
                page[..chunk.len()].copy_from_slice(chunk);
            }
        }
    }
    // SAFETY: makes the CPU see the instructions just written.
    unsafe { asm!("fence.i") };
    Some((space, header.entry))
}

/// Reads a structure; None if it does not fit or is not aligned, which real ELF files never do.
/// Unaligned reads would work too, but take 300 bytes more code.
///
/// # Safety
/// Every bit pattern must be a valid T.
unsafe fn read<T>(bytes: &[u8], offset: usize) -> Option<T> {
    let start = bytes.get(offset..)?.get(..size_of::<T>())?.as_ptr().cast::<T>();
    // SAFETY: the length and alignment are checked, and the caller vouches for the contents.
    start.is_aligned().then(|| unsafe { start.read() })
}
