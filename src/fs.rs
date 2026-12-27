//! The file system. tools/mkdisk.rs and user/sys.rs use this same file, so it depends on nothing else.
//!
//! Sector 0 holds MAGIC, sectors 1 to 8 the directory, then every file has its own fixed 64 KB area.
// shortcut: at most 64 files of 64 KB; needs block allocation when either limit hurts

pub const SECTOR_SIZE: usize = 512;
pub type Sector = [u8; SECTOR_SIZE];

pub const MAGIC: &[u8] = b"PELOS FS 1";
pub const MAX_SIZE: usize = FILE_SECTORS * SECTOR_SIZE;
pub const DISK_SIZE: usize = (FILES_START + MAX_FILES * FILE_SECTORS) * SECTOR_SIZE;

const MAX_FILES: usize = 64;
const FILE_SECTORS: usize = 128;
const FILES_START: usize = 1 + MAX_FILES / ENTRIES_PER_SECTOR;

// A directory entry is a zero-padded name, a 4-byte little-endian size and 4 zero bytes. An empty name marks a free entry.
const ENTRY_SIZE: usize = 64;
pub const NAME_SIZE: usize = 56;
const ENTRIES_PER_SECTOR: usize = SECTOR_SIZE / ENTRY_SIZE;
type Entry = [u8; ENTRY_SIZE];

/// A disk with a buffer for one sector. None means the device reported an error.
pub trait Disk {
    fn buffer(&mut self) -> &mut Sector;
    /// Fills the buffer from the disk.
    fn read(&mut self, sector: usize) -> Option<()>;
    /// Stores the buffer on the disk.
    fn write(&mut self, sector: usize) -> Option<()>;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Error {
    NotFound,
    BadName,
    TooBig,
    Full,
    Disk,
    NoDisk,
    BadAddress,
    NoNetwork,
}

impl Error {
    pub fn text(&self) -> &'static str {
        match self {
            Error::NotFound => "dosya bulunamadı",
            Error::BadName => "geçersiz ad",
            Error::TooBig => "en fazla 64 KB",
            Error::Full => "disk dolu",
            Error::Disk => "disk hatası",
            Error::NoDisk => "disk yok",
            Error::BadAddress => "geçersiz adres",
            Error::NoNetwork => "ağ yok",
        }
    }

    /// How system calls return this error.
    pub fn code(self) -> isize {
        -1 - self as isize
    }

    pub fn from_code(code: isize) -> Error {
        use Error::*;
        let all = [NotFound, BadName, TooBig, Full, Disk, NoDisk, BadAddress, NoNetwork];
        all.into_iter().find(|error| error.code() == code).unwrap_or(Disk)
    }
}

pub struct Fs<D> {
    disk: D,
}

impl<D: Disk> Fs<D> {
    /// None means the disk does not hold this file system.
    pub fn mount(mut disk: D) -> Option<Fs<D>> {
        disk.read(0)?;
        disk.buffer().starts_with(MAGIC).then_some(Fs { disk })
    }

    /// Calls `f` with every file's name and size.
    pub fn list(&mut self, mut f: impl FnMut(&[u8], usize)) -> Result<(), Error> {
        for id in 0..MAX_FILES {
            let entry = self.entry(id)?;
            if entry[0] != 0 {
                f(name(entry), size(entry));
            }
        }
        Ok(())
    }

    /// Fills the start of `buf` and returns the file's size.
    pub fn read(&mut self, file: &[u8], buf: &mut [u8; MAX_SIZE]) -> Result<usize, Error> {
        let id = self.find(file)?;
        let size = size(self.entry(id)?);
        let data = buf.get_mut(..size).ok_or(Error::Disk)?;
        for (i, chunk) in data.chunks_mut(SECTOR_SIZE).enumerate() {
            self.disk.read(first_sector(id) + i).ok_or(Error::Disk)?;
            chunk.copy_from_slice(&self.disk.buffer()[..chunk.len()]);
        }
        Ok(size)
    }

    /// Creates the file or replaces its contents.
    // shortcut: replaces in place, so a power cut in the middle leaves a mix of old and new data
    pub fn write(&mut self, file: &[u8], data: &[u8]) -> Result<(), Error> {
        if file.is_empty() || file.len() > NAME_SIZE || file.iter().any(|&byte| byte <= b' ' || byte == 0x7f) {
            return Err(Error::BadName);
        }
        if data.len() > MAX_SIZE {
            return Err(Error::TooBig);
        }
        let id = match self.find(file) {
            Err(Error::NotFound) => self.find_entry(b"")?.ok_or(Error::Full)?,
            found => found?,
        };
        for (i, chunk) in data.chunks(SECTOR_SIZE).enumerate() {
            let buffer = self.disk.buffer();
            buffer.fill(0);
            buffer[..chunk.len()].copy_from_slice(chunk);
            self.disk.write(first_sector(id) + i).ok_or(Error::Disk)?;
        }
        // The entry goes last, so a new file appears only once its data is on the disk.
        self.set_entry(id, file, data.len())
    }

    pub fn remove(&mut self, file: &[u8]) -> Result<(), Error> {
        let id = self.find(file)?;
        self.set_entry(id, b"", 0)
    }

    fn find(&mut self, file: &[u8]) -> Result<usize, Error> {
        if file.is_empty() {
            return Err(Error::NotFound);
        }
        self.find_entry(file)?.ok_or(Error::NotFound)
    }

    /// Finds the entry with this name; the empty name finds a free one.
    fn find_entry(&mut self, file: &[u8]) -> Result<Option<usize>, Error> {
        for id in 0..MAX_FILES {
            if name(self.entry(id)?) == file {
                return Ok(Some(id));
            }
        }
        Ok(None)
    }

    /// Loads the entry's sector and returns the entry inside it.
    fn entry(&mut self, id: usize) -> Result<&mut Entry, Error> {
        self.disk.read(1 + id / ENTRIES_PER_SECTOR).ok_or(Error::Disk)?;
        Ok(&mut self.disk.buffer().as_chunks_mut().0[id % ENTRIES_PER_SECTOR])
    }

    fn set_entry(&mut self, id: usize, file: &[u8], size: usize) -> Result<(), Error> {
        let entry = self.entry(id)?;
        entry.fill(0);
        entry[..file.len()].copy_from_slice(file);
        entry[NAME_SIZE..][..4].copy_from_slice(&(size as u32).to_le_bytes());
        self.disk.write(1 + id / ENTRIES_PER_SECTOR).ok_or(Error::Disk)
    }
}

fn first_sector(id: usize) -> usize {
    FILES_START + id * FILE_SECTORS
}

fn name(entry: &Entry) -> &[u8] {
    entry[..NAME_SIZE].split(|&byte| byte == 0).next().unwrap_or(b"")
}

fn size(entry: &Entry) -> usize {
    let size = [entry[NAME_SIZE], entry[NAME_SIZE + 1], entry[NAME_SIZE + 2], entry[NAME_SIZE + 3]];
    u32::from_le_bytes(size) as usize
}
