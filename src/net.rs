//! Driver for the virtual network card. It only moves raw Ethernet frames; everything above that,
//! from IP to encryption, belongs in user programs.
//!
//! Every program sees all received frames, as if each had its own card on the same cable. So any
//! number of them can use the network at the same time.

use core::{ptr, slice};

use crate::fs::Error;
use crate::mem::{self, PAGE_SIZE};
use crate::virtio::{self, DEVICE_WRITES, Descriptor, Device, QUEUE_LEN, Queue};

const KIND: u32 = 1;
const HAS_ADDRESS: u32 = 1 << 5;

const RECEIVE: u32 = 0;
const SEND: u32 = 1;

/// The device puts this many bytes before each frame. All zero means nothing special.
const HEADER_SIZE: usize = 12;
const MAX_FRAME: usize = 1514;

/// How many received frames stay readable. The other buffers wait for new frames.
const KEPT: u16 = QUEUE_LEN as u16 / 2;

/// The only buffer for sending, in a page of its own.
#[repr(C)]
struct Outgoing {
    header: [u8; HEADER_SIZE],
    frame: [u8; MAX_FRAME],
}

pub struct Net {
    device: Device,
    receiver: *mut Queue,
    /// The number of the oldest frame that is still readable.
    oldest: u16,
    sender: *mut Queue,
    outgoing: *mut Outgoing,
    sent: u16,
}

static mut NET: Option<Net> = None;

/// Returns the network card. It stays off until the first call.
pub fn device() -> Result<&'static mut Net, Error> {
    // SAFETY: kernel code holds the lock in trap.rs, and no caller keeps the reference.
    let net = unsafe { &mut *&raw mut NET };
    if net.is_none() {
        *net = Net::find();
    }
    net.as_mut().ok_or(Error::NoNetwork)
}

impl Net {
    fn find() -> Option<Net> {
        let device = Device::find(KIND, HAS_ADDRESS)?;
        let receiver: *mut Queue = ptr::from_mut(mem::alloc()?).cast();
        let sender: *mut Queue = ptr::from_mut(mem::alloc()?).cast();
        let outgoing: *mut Outgoing = ptr::from_mut(mem::alloc()?).cast();
        // SAFETY: the pages are zeroed and never freed, and the device is not running yet.
        unsafe {
            for descriptor in &mut (*receiver).descriptors {
                let addr = ptr::from_mut(mem::alloc()?).addr();
                *descriptor = Descriptor { addr, len: PAGE_SIZE as u32, flags: DEVICE_WRITES, next: 0 };
            }
            (*sender).descriptors[0].addr = outgoing.addr();
            device.add_queue(RECEIVE, receiver, QUEUE_LEN)?;
            device.add_queue(SEND, sender, QUEUE_LEN)?;
        }
        device.start();
        for i in 0..QUEUE_LEN {
            // SAFETY: every descriptor has its own page.
            unsafe { device.submit(RECEIVE, receiver, i, i as u16) };
        }
        Some(Net { device, receiver, oldest: 0, sender, outgoing, sent: 0 })
    }

    /// The card's hardware address.
    pub fn address(&self) -> [u8; 6] {
        core::array::from_fn(|i| self.device.config(i))
    }

    /// Sends a frame that `fill` writes; None if it is too long or `fill` fails.
    pub fn send(&mut self, len: usize, fill: impl FnOnce(&mut [u8]) -> Option<()>) -> Option<()> {
        let sender = self.sender;
        // SAFETY: the page belongs to this driver, and the device is idle outside this function.
        unsafe {
            fill((&mut (*self.outgoing).frame).get_mut(..len)?)?;
            (*sender).descriptors[0].len = (HEADER_SIZE + len) as u32;
            self.device.submit(SEND, sender, 0, self.sent);
            self.sent = self.sent.wrapping_add(1);
            while virtio::finished(sender) != self.sent {}
        }
        Some(())
    }

    /// Passes the first readable frame from number `next` on to `take`, and moves `next` past it.
    /// None if there is none. A program that falls far behind misses frames.
    pub fn receive<R>(&mut self, next: &mut u16, take: impl FnOnce(&[u8]) -> R) -> Option<R> {
        let receiver = self.receiver;
        // SAFETY: the device leaves a finished buffer alone until submit hands it back.
        unsafe {
            let finished = virtio::finished(receiver);
            while finished.wrapping_sub(self.oldest) > KEPT {
                let (descriptor, _) = virtio::result(receiver, self.oldest);
                // All buffers were submitted once at the start, so the count is that much ahead.
                self.device.submit(RECEIVE, receiver, descriptor, self.oldest.wrapping_add(QUEUE_LEN as u16));
                self.oldest = self.oldest.wrapping_add(1);
            }
            if finished.wrapping_sub(*next) > KEPT {
                *next = self.oldest;
            }
            if finished == *next {
                return None;
            }
            let (descriptor, len) = virtio::result(receiver, *next);
            *next = next.wrapping_add(1);
            let page = slice::from_raw_parts((*receiver).descriptors[descriptor].addr as *const u8, PAGE_SIZE);
            Some(take(page.get(HEADER_SIZE..len).unwrap_or(&[])))
        }
    }
}
