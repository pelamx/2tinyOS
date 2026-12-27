//! Driver for the virtual network card. It only moves raw Ethernet frames; everything above that,
//! from IP to encryption, belongs in user programs.
// shortcut: programs share one queue of received frames; give each its own when two need the network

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

/// The send queue and its only buffer, in one page.
#[repr(C)]
struct Sender {
    queue: Queue,
    header: [u8; HEADER_SIZE],
    frame: [u8; MAX_FRAME],
}

const _: () = assert!(size_of::<Sender>() <= PAGE_SIZE);

pub struct Net {
    device: Device,
    receiver: *mut Queue,
    received: u16,
    sender: *mut Sender,
    sent: u16,
}

static mut NET: Option<Net> = None;

/// Returns the network card. It stays off until the first call.
pub fn device() -> Result<&'static mut Net, Error> {
    // SAFETY: there is one core, kernel code is not interrupted, and no caller keeps the reference.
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
        let sender: *mut Sender = ptr::from_mut(mem::alloc()?).cast();
        // SAFETY: the pages are zeroed and never freed, and the device is not running yet.
        unsafe {
            for descriptor in &mut (*receiver).descriptors {
                let addr = ptr::from_mut(mem::alloc()?).addr();
                *descriptor = Descriptor { addr, len: PAGE_SIZE as u32, flags: DEVICE_WRITES, next: 0 };
            }
            (*sender).queue.descriptors[0].addr = (&raw mut (*sender).header).addr();
            device.add_queue(RECEIVE, receiver)?;
            device.add_queue(SEND, sender.cast())?;
        }
        device.start();
        for i in 0..QUEUE_LEN {
            // SAFETY: every descriptor has its own page.
            unsafe { device.submit(RECEIVE, receiver, i, i as u16) };
        }
        Some(Net { device, receiver, received: 0, sender, sent: 0 })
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
            fill((&mut (*sender).frame).get_mut(..len)?)?;
            (*sender).queue.descriptors[0].len = (HEADER_SIZE + len) as u32;
            self.device.submit(SEND, sender.cast(), 0, self.sent);
            self.sent = self.sent.wrapping_add(1);
            while virtio::finished(sender.cast()) != self.sent {}
        }
        Some(())
    }

    /// Passes the oldest received frame to `take`; None if there is none.
    pub fn receive<R>(&mut self, take: impl FnOnce(&[u8]) -> R) -> Option<R> {
        let receiver = self.receiver;
        // SAFETY: the device leaves a finished buffer alone until submit hands it back.
        unsafe {
            if virtio::finished(receiver) == self.received {
                return None;
            }
            let (descriptor, len) = virtio::result(receiver, self.received);
            let page = (*receiver).descriptors[descriptor].addr as *const u8;
            let page = slice::from_raw_parts(page, PAGE_SIZE);
            let result = take(page.get(HEADER_SIZE..len).unwrap_or(&[]));
            // All buffers were submitted once at the start, so the count is that much ahead.
            self.device.submit(RECEIVE, receiver, descriptor, self.received.wrapping_add(QUEUE_LEN as u16));
            self.received = self.received.wrapping_add(1);
            Some(result)
        }
    }
}
