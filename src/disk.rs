//! Driver for the virtual disk.

use core::ptr;

use crate::fs::{SECTOR_SIZE, Sector};
use crate::mem::{self, PAGE_SIZE};
use crate::virtio::{self, DEVICE_WRITES, Descriptor, Device, NEXT, Queue};

const KIND: u32 = 2;

/// Everything shared with the device; it fits in one page.
#[repr(C)]
struct Shared {
    queue: Queue,
    // The request's header
    to_disk: u32,
    reserved: u32,
    sector: usize,
    data: Sector,
    status: u8,
}

const _: () = assert!(size_of::<Shared>() <= PAGE_SIZE);

pub struct Disk {
    device: Device,
    shared: *mut Shared,
    requests: u16,
}

impl Disk {
    /// Finds and starts the first disk.
    pub fn find() -> Option<Disk> {
        let device = Device::find(KIND, 0)?;
        let shared: *mut Shared = ptr::from_mut(mem::alloc()?).cast();
        // SAFETY: the page is zeroed, never freed, and the device is not running yet.
        unsafe {
            let header = (&raw mut (*shared).to_disk).addr();
            let data = (&raw mut (*shared).data).addr();
            let status = (&raw mut (*shared).status).addr();
            (*shared).queue.descriptors[0] = Descriptor { addr: header, len: 16, flags: NEXT, next: 1 };
            // transfer sets the data's flags.
            (*shared).queue.descriptors[1] = Descriptor { addr: data, len: SECTOR_SIZE as u32, flags: 0, next: 2 };
            (*shared).queue.descriptors[2] = Descriptor { addr: status, len: 1, flags: DEVICE_WRITES, next: 0 };
            device.add_queue(0, shared.cast())?;
        }
        device.start();
        Some(Disk { device, shared, requests: 0 })
    }

    /// Moves one sector between the disk and the buffer, and waits until it is done.
    fn transfer(&mut self, sector: usize, to_disk: bool) -> Option<()> {
        let shared = self.shared;
        // SAFETY: the page belongs to this driver, and the device is idle until submit.
        unsafe {
            (*shared).to_disk = to_disk as u32;
            (*shared).sector = sector;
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
    /// The device reads and writes this buffer directly.
    fn buffer(&mut self) -> &mut Sector {
        // SAFETY: no request is running between calls, so nothing else touches the page.
        unsafe { &mut (*self.shared).data }
    }

    fn read(&mut self, sector: usize) -> Option<()> {
        self.transfer(sector, false)
    }

    fn write(&mut self, sector: usize) -> Option<()> {
        self.transfer(sector, true)
    }
}
