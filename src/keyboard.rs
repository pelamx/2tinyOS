//! Keys typed while a program runs. The program takes them, and the shell gets what is left.

/// A ring buffer; the u8 positions wrap around by themselves.
struct Queue {
    bytes: [u8; 256],
    start: u8,
    end: u8,
}

static mut QUEUE: Queue = Queue { bytes: [0; 256], start: 0, end: 0 };

fn queue() -> &'static mut Queue {
    // SAFETY: there is one core, kernel code is not interrupted, and no caller keeps the reference.
    unsafe { &mut *&raw mut QUEUE }
}

/// Drops the key when the queue is full.
pub fn push(byte: u8) {
    let queue = queue();
    let next = queue.end.wrapping_add(1);
    if next != queue.start {
        queue.bytes[queue.end as usize] = byte;
        queue.end = next;
    }
}

pub fn pop() -> Option<u8> {
    let queue = queue();
    if queue.start == queue.end {
        return None;
    }
    let byte = queue.bytes[queue.start as usize];
    queue.start = queue.start.wrapping_add(1);
    Some(byte)
}

/// True when the program falls behind and new keys should come in slowly.
pub fn is_crowded() -> bool {
    let queue = queue();
    queue.end.wrapping_sub(queue.start) > 128
}
