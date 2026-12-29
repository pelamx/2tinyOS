//! Driver for the virtual disk.

use core::ptr;

use crate::fs::{BLOCK_SIZE, Block};
use crate::mem::{self, PAGE_SIZE};
use crate::virtio::{self, DEVICE_WRITES, Descriptor, Device, NEXT, QUEUE_LEN, Queue};

const KIND: u32 = 2;
/// The device counts in sectors of 512 bytes.
const SECTORS_PER_BLOCK: usize = BLOCK_SIZE / 512;

/// What is shared with the device besides the data; it fits in one page.
#[repr(C)]
struct Shared {
    queue: Queue,
    // The request's header
    to_disk: u32,
    reserved: u32,
    sector: usize,
    status: u8,
}

const _: () = assert!(size_of::<Shared>() <= PAGE_SIZE);

pub struct Disk {
    device: Device,
    shared: *mut Shared,
    data: *mut Block,
    requests: u16,
}

impl Disk {
    /// Finds and starts the first disk.
    pub fn find() -> Option<Disk> {
        let device = Device::find(KIND, 0)?;
        let shared: *mut Shared = ptr::from_mut(mem::alloc()?).cast();
        let data: *mut Block = ptr::from_mut(mem::alloc()?).cast();
        // SAFETY: the pages are zeroed, never freed, and the device is not running yet.
        unsafe {
            let header = (&raw mut (*shared).to_disk).addr();
            let status = (&raw mut (*shared).status).addr();
            (*shared).queue.descriptors[0] = Descriptor { addr: header, len: 16, flags: NEXT, next: 1 };
            // transfer sets the data's flags.
            (*shared).queue.descriptors[1] = Descriptor { addr: data.addr(), len: BLOCK_SIZE as u32, flags: 0, next: 2 };
            (*shared).queue.descriptors[2] = Descriptor { addr: status, len: 1, flags: DEVICE_WRITES, next: 0 };
            device.add_queue(0, shared.cast(), QUEUE_LEN)?;
        }
        device.start();
        Some(Disk { device, shared, data, requests: 0 })
    }

    /// Moves one block between the disk and the buffer, and waits until it is done.
    fn transfer(&mut self, block: usize, to_disk: bool) -> Option<()> {
        let shared = self.shared;
        // SAFETY: the page belongs to this driver, and the device is idle until submit.
        unsafe {
            (*shared).to_disk = to_disk as u32;
            (*shared).sector = block * SECTORS_PER_BLOCK;
            (*shared).status = 0xff;
            (*shared).queue.descriptors[1].flags = if to_disk { NEXT } else { NEXT | DEVICE_WRITES };
            self.device.submit(0, shared.cast(), 0, self.requests);
            self.requests = self.requests.wrapping_add(1);
            while virtio::finished(shared.cast()) != self.requests {}
            ((&raw const (*shared).status).read_volatile() == 0).then_some(())
        }
    }
}

impl crate::fs::Disk for Disk {
    fn size(&self) -> usize {
        usize::from_le_bytes(core::array::from_fn(|i| self.device.config(i))) / SECTORS_PER_BLOCK
    }

    /// The device reads and writes this buffer directly.
    fn buffer(&mut self) -> &mut Block {
        // SAFETY: no request is running between calls, so nothing else touches the page.
        unsafe { &mut *self.data }
    }

    fn read(&mut self, block: usize) -> Option<()> {
        self.transfer(block, false)
    }

    fn write(&mut self, block: usize) -> Option<()> {
        self.transfer(block, true)
    }
}
