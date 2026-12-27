//! The mounted disk, shared by the shell and the system calls.

use crate::fs::{Error, Fs, MAX_SIZE};
use crate::virtio::Disk;

static mut FS: Option<Fs<Disk>> = None;
/// Holds one whole file; too big for a stack. Aligned, so the ELF loader can read headers in place.
#[repr(align(8))]
struct File([u8; MAX_SIZE]);

static mut FILE: File = File([0; MAX_SIZE]);

/// Returns whether a usable disk was found.
pub fn init() -> bool {
    let fs = Disk::find().and_then(Fs::mount);
    let found = fs.is_some();
    // SAFETY: as in with().
    unsafe { FS = fs };
    found
}

/// Runs `f` with the file system and a buffer for one file. Calls must not be nested.
// shortcut: everything else waits during disk access; needs a sleeping lock on slow disks
pub fn with<R>(f: impl FnOnce(&mut Fs<Disk>, &mut [u8; MAX_SIZE]) -> Result<R, Error>) -> Result<R, Error> {
    // SAFETY: there is one core, and kernel code is not interrupted.
    unsafe { f((*&raw mut FS).as_mut().ok_or(Error::NoDisk)?, &mut (*&raw mut FILE).0) }
}
