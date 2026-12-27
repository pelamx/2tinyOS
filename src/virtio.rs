//! Driver for QEMU's virtual disk (virtio-blk over MMIO, version 2).

use core::arch::asm;
use core::ptr;

use crate::fs::{SECTOR_SIZE, Sector};
use crate::mem::{self, PAGE_SIZE};

// Register offsets
const MAGIC: usize = 0x00;
const VERSION: usize = 0x04;
const DEVICE_ID: usize = 0x08;
const DRIVER_FEATURES: usize = 0x20;
const DRIVER_FEATURES_SELECT: usize = 0x24;
const QUEUE_SELECT: usize = 0x30;
const QUEUE_SIZE_MAX: usize = 0x34;
const QUEUE_SIZE: usize = 0x38;
const QUEUE_READY: usize = 0x44;
const QUEUE_NOTIFY: usize = 0x50;
const STATUS: usize = 0x70;
const QUEUE_DESC: usize = 0x80;
const QUEUE_AVAIL: usize = 0x90;
const QUEUE_USED: usize = 0xa0;

// Status bits
const ACKNOWLEDGE: u32 = 1;
const DRIVER: u32 = 2;
const DRIVER_OK: u32 = 4;
const FEATURES_OK: u32 = 8;

// Descriptor flags
const NEXT: u16 = 1;
const DEVICE_WRITES: u16 = 2;

const QUEUE_LEN: usize = 4; // a request takes 3 descriptors, and the length must be a power of two

#[repr(C)]
struct Descriptor {
    addr: u64,
    len: u32,
    flags: u16,
    next: u16,
}

#[repr(C)]
struct Avail {
    flags: u16,
    index: u16,
    ring: [u16; QUEUE_LEN],
    unused: u16,
}

#[repr(C)]
struct Used {
    flags: u16,
    index: u16,
    ring: [[u32; 2]; QUEUE_LEN],
    unused: u16,
}

#[repr(C)]
struct Header {
    kind: u32,
    reserved: u32,
    sector: u64,
}

/// Everything shared with the device; it fits in one page.
#[repr(C)]
struct Shared {
    descriptors: [Descriptor; QUEUE_LEN],
    avail: Avail,
    used: Used,
    header: Header,
    data: Sector,
    status: u8,
}

const _: () = assert!(size_of::<Shared>() <= PAGE_SIZE);

pub struct Disk {
    registers: usize,
    shared: *mut Shared,
    requests: u16,
}

impl Disk {
    /// Finds and starts the first disk.
    pub fn find() -> Option<Disk> {
        let registers = mem::device_pages().find(|&base| {
            read(base, MAGIC) == 0x7472_6976 && read(base, VERSION) == 2 && read(base, DEVICE_ID) == 2
        })?;
        let mut status = 0;
        let mut add_status = |bit| {
            status |= bit;
            write(registers, STATUS, status);
        };
        add_status(0); // reset
        add_status(ACKNOWLEDGE);
        add_status(DRIVER);
        // Accept no optional feature, only VERSION_1 (bit 32), which is mandatory.
        write(registers, DRIVER_FEATURES_SELECT, 0);
        write(registers, DRIVER_FEATURES, 0);
        write(registers, DRIVER_FEATURES_SELECT, 1);
        write(registers, DRIVER_FEATURES, 1);
        add_status(FEATURES_OK);
        write(registers, QUEUE_SELECT, 0);
        if read(registers, STATUS) & FEATURES_OK == 0 || read(registers, QUEUE_SIZE_MAX) < QUEUE_LEN as u32 {
            return None;
        }

        // The kernel maps RAM one to one, so this is also the address the device sees.
        let shared: *mut Shared = ptr::from_mut(mem::alloc()?).cast();
        write(registers, QUEUE_SIZE, QUEUE_LEN as u32);
        // SAFETY: only computes addresses inside the page.
        let (avail, used) = unsafe { ((&raw mut (*shared).avail).addr(), (&raw mut (*shared).used).addr()) };
        let set_address = |register, addr: usize| {
            write(registers, register, addr as u32);
            write(registers, register + 4, 0); // RAM ends below 4 GiB
        };
        set_address(QUEUE_DESC, shared.addr());
        set_address(QUEUE_AVAIL, avail);
        set_address(QUEUE_USED, used);
        write(registers, QUEUE_READY, 1);
        add_status(DRIVER_OK);
        Some(Disk { registers, shared, requests: 0 })
    }

    /// Moves one sector between the disk and `shared.data`, and waits until it is done.
    fn transfer(&mut self, sector: usize, to_disk: bool) -> Option<()> {
        let shared = self.shared;
        // SAFETY: the page belongs to this driver, and the device is idle until it is notified.
        unsafe {
            (*shared).header = Header { kind: to_disk as u32, reserved: 0, sector: sector as u64 };
            (*shared).status = 0xff;
            let header = (&raw mut (*shared).header).addr() as u64;
            let data = (&raw mut (*shared).data).addr() as u64;
            let status = (&raw mut (*shared).status).addr() as u64;
            let data_flags = if to_disk { NEXT } else { NEXT | DEVICE_WRITES };
            (*shared).descriptors[0] = Descriptor { addr: header, len: 16, flags: NEXT, next: 1 };
            (*shared).descriptors[1] = Descriptor { addr: data, len: SECTOR_SIZE as u32, flags: data_flags, next: 2 };
            (*shared).descriptors[2] = Descriptor { addr: status, len: 1, flags: DEVICE_WRITES, next: 0 };
            (*shared).avail.flags = 1; // no interrupts, this driver polls
            (*shared).avail.ring[self.requests as usize % QUEUE_LEN] = 0;
            self.requests = self.requests.wrapping_add(1);
            fence();
            (&raw mut (*shared).avail.index).write_volatile(self.requests);
            fence();
            write(self.registers, QUEUE_NOTIFY, 0);
            while (&raw const (*shared).used.index).read_volatile() != self.requests {
                core::hint::spin_loop();
            }
            fence();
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

/// Orders memory accesses against the device's.
fn fence() {
    // SAFETY: has no effect besides ordering.
    unsafe { asm!("fence") };
}

fn read(base: usize, register: usize) -> u32 {
    // SAFETY: base comes from device_pages, and reading these registers has no side effects.
    unsafe { ((base + register) as *const u32).read_volatile() }
}

fn write(base: usize, register: usize, value: u32) {
    // SAFETY: base comes from device_pages; the driver follows the virtio start-up order.
    unsafe { ((base + register) as *mut u32).write_volatile(value) };
}
