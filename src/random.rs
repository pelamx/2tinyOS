//! Driver for the virtual random number generator.

use core::{ptr, slice};

use crate::fs::Error;
use crate::mem::{self, PAGE_SIZE};
use crate::virtio::{self, DEVICE_WRITES, Descriptor, Device, Queue};

const KIND: u32 = 4;
/// QEMU allows no more. The places after these stay unused.
const PLACES: usize = 8;

struct Random {
    device: Device,
    queue: *mut Queue,
    requests: u16,
}

static mut RANDOM: Option<Random> = None;

/// Passes up to `len` random bytes on to `take`, at least one.
pub fn read<R>(len: usize, take: impl FnOnce(&[u8]) -> R) -> Result<R, Error> {
    // SAFETY: kernel code holds the lock in trap.rs, and the reference does not leave this function.
    let random = unsafe { &mut *&raw mut RANDOM };
    if random.is_none() {
        *random = find();
    }
    let random = random.as_mut().ok_or(Error::NotFound)?;
    let queue = random.queue;
    // SAFETY: the pages belong to this driver, and the device is idle outside this function.
    unsafe {
        (*queue).descriptors[0].len = len.clamp(1, PAGE_SIZE) as u32;
        random.device.submit(0, queue, 0, random.requests);
        while virtio::finished(queue) == random.requests {}
        // Every request uses descriptor 0, so only the answers need the shorter ring's place.
        let (_, done) = virtio::result(queue, random.requests % PLACES as u16);
        random.requests = random.requests.wrapping_add(1);
        let data = (*queue).descriptors[0].addr as *const u8;
        Ok(take(slice::from_raw_parts(data, done.min(len).min(PAGE_SIZE))))
    }
}

fn find() -> Option<Random> {
    let device = Device::find(KIND, 0)?;
    let queue: *mut Queue = ptr::from_mut(mem::alloc()?).cast();
    let addr = ptr::from_mut(mem::alloc()?).addr();
    // SAFETY: the pages are zeroed and never freed, and the device is not running yet.
    unsafe {
        (*queue).descriptors[0] = Descriptor { addr, len: 0, flags: DEVICE_WRITES, next: 0 };
        device.add_queue(0, queue, PLACES)?;
    }
    device.start();
    Some(Random { device, queue, requests: 0 })
}
