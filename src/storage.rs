//! The mounted disk.

use crate::disk::Disk;
use crate::fs::{Error, Fs};
use crate::task;

static mut FS: Option<Fs<Disk>> = None;

/// Returns whether a usable disk was found.
pub fn init() -> bool {
    let fs = Disk::find().and_then(Fs::mount);
    let found = fs.is_some();
    // SAFETY: as in with().
    unsafe { FS = fs };
    found
}

/// Runs `f` with the file system and the rights of the current program. Calls must not be nested.
// shortcut: everything else waits during disk access; needs a sleeping lock on slow disks
pub fn with<R>(f: impl FnOnce(&mut Fs<Disk>) -> Result<R, Error>) -> Result<R, Error> {
    // SAFETY: kernel code holds the lock in trap.rs.
    let fs = unsafe { (*&raw mut FS).as_mut().ok_or(Error::NoDisk)? };
    fs.user = task::users().0;
    f(fs)
}
