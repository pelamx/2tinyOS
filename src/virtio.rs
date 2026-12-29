//! What QEMU's virtual devices have in common (virtio over MMIO, version 2).

use core::arch::asm;

use crate::mem;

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
const CONFIG: usize = 0x100;

// Status bits
const ACKNOWLEDGE: u32 = 1;
const DRIVER: u32 = 2;
const DRIVER_OK: u32 = 4;
const FEATURES_OK: u32 = 8;

// Descriptor flags
pub const NEXT: u16 = 1;
pub const DEVICE_WRITES: u16 = 2;

pub const QUEUE_LEN: usize = 128; // must be a power of two

#[repr(C)]
pub struct Descriptor {
    pub addr: usize,
    pub len: u32,
    pub flags: u16,
    pub next: u16,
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

/// Memory shared with the device. RAM is mapped one to one, so both sides see the same addresses.
#[repr(C)]
pub struct Queue {
    pub descriptors: [Descriptor; QUEUE_LEN],
    avail: Avail,
    used: Used,
}

const _: () = assert!(size_of::<Queue>() <= mem::PAGE_SIZE);

/// How many requests the device has finished, counted from its start.
///
/// # Safety
/// `queue` must be valid.
pub unsafe fn finished(queue: *const Queue) -> u16 {
    // SAFETY: the caller vouches for the queue; the device changes the index at any time.
    let index = unsafe { (&raw const (*queue).used.index).read_volatile() };
    fence();
    index
}

/// The descriptor and the number of bytes written for a finished request.
///
/// # Safety
/// `queue` must be valid and request number `count` finished.
pub unsafe fn result(queue: *const Queue, count: u16) -> (usize, usize) {
    // SAFETY: the device does not touch this entry again before the driver submits more.
    let [descriptor, len] = unsafe { (*queue).used.ring[count as usize % QUEUE_LEN] };
    (descriptor as usize % QUEUE_LEN, len as usize)
}

pub struct Device {
    registers: usize,
}

impl Device {
    /// Finds the first device of this kind and agrees on the features. Queues come next, then start.
    pub fn find(kind: u32, features: u32) -> Option<Device> {
        let registers = mem::device_pages().find(|&base| {
            read(base, MAGIC) == 0x7472_6976 && read(base, VERSION) == 2 && read(base, DEVICE_ID) == kind
        })?;
        write(registers, STATUS, 0); // reset
        write(registers, STATUS, ACKNOWLEDGE);
        write(registers, STATUS, ACKNOWLEDGE | DRIVER);
        write(registers, DRIVER_FEATURES_SELECT, 0);
        write(registers, DRIVER_FEATURES, features);
        // Bit 32 is VERSION_1, which is mandatory.
        write(registers, DRIVER_FEATURES_SELECT, 1);
        write(registers, DRIVER_FEATURES, 1);
        write(registers, STATUS, ACKNOWLEDGE | DRIVER | FEATURES_OK);
        (read(registers, STATUS) & FEATURES_OK != 0).then_some(Device { registers })
    }

    /// The device uses the first `len` places of both rings; a power of two up to QUEUE_LEN.
    ///
    /// # Safety
    /// `queue` must be zeroed memory that stays valid forever.
    pub unsafe fn add_queue(&self, index: u32, queue: *mut Queue, len: usize) -> Option<()> {
        write(self.registers, QUEUE_SELECT, index);
        if read(self.registers, QUEUE_SIZE_MAX) < len as u32 {
            return None;
        }
        write(self.registers, QUEUE_SIZE, len as u32);
        let set_address = |register, addr: usize| {
            write(self.registers, register, addr as u32);
            write(self.registers, register + 4, (addr >> 32) as u32);
        };
        // SAFETY: the caller vouches for the memory, and the device does not use it yet.
        unsafe {
            (*queue).avail.flags = 1; // no interrupts, the drivers poll
            set_address(QUEUE_DESC, queue.addr());
            set_address(QUEUE_AVAIL, (&raw mut (*queue).avail).addr());
            set_address(QUEUE_USED, (&raw mut (*queue).used).addr());
        }
        write(self.registers, QUEUE_READY, 1);
        Some(())
    }

    pub fn start(&self) {
        write(self.registers, STATUS, ACKNOWLEDGE | DRIVER | FEATURES_OK | DRIVER_OK);
    }

    /// Hands a request to the device; `count` is the number of requests before it.
    ///
    /// # Safety
    /// `queue` must be this device's, and the descriptor must point to memory the device may use.
    pub unsafe fn submit(&self, index: u32, queue: *mut Queue, descriptor: usize, count: u16) {
        // SAFETY: the caller vouches for the queue; the fences make the device see complete requests.
        unsafe {
            (*queue).avail.ring[count as usize % QUEUE_LEN] = descriptor as u16;
            fence();
            (&raw mut (*queue).avail.index).write_volatile(count.wrapping_add(1));
        }
        fence();
        write(self.registers, QUEUE_NOTIFY, index);
    }

    /// Reads a byte of the settings that are specific to the kind of device.
    pub fn config(&self, offset: usize) -> u8 {
        // SAFETY: the settings follow the common registers in the same mapped page.
        unsafe { ((self.registers + CONFIG + offset) as *const u8).read_volatile() }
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
