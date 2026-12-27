//! The file system. tools/mkdisk.rs and user/sys.rs use this same file, so it depends on nothing else.
//!
//! Block 0 holds MAGIC and the place of the directory. A file is one unbroken run of blocks, and
//! whatever the directory does not mention is free. New data never touches old data: the directory
//! changes last, in one block, so after a crash a file is either the old or the new one.

pub const BLOCK_SIZE: usize = 4096;
pub type Block = [u8; BLOCK_SIZE];

pub const MAGIC: &[u8; 16] = b"PELOS FS 3\0\0\0\0\0\0";

pub const NAME_SIZE: usize = 112;
const ENTRIES_PER_BLOCK: usize = BLOCK_SIZE / size_of::<Entry>();

/// A directory entry. An empty name marks a free one. The numbers are little-endian.
#[repr(C)]
#[derive(Clone, Copy)]
struct Entry {
    name: [u8; NAME_SIZE],
    file: File,
}

/// Where a file's data is. Block 0 describes the directory in the same way.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct File {
    start: usize,
    pub size: usize,
}

impl File {
    fn end(&self) -> usize {
        self.start + self.size.div_ceil(BLOCK_SIZE)
    }
}

/// A disk with a buffer for one block, aligned to 8 bytes. None means the device reported an error.
pub trait Disk {
    /// The number of blocks.
    fn size(&self) -> usize;
    fn buffer(&mut self) -> &mut Block;
    /// Fills the buffer from the disk.
    fn read(&mut self, block: usize) -> Option<()>;
    /// Stores the buffer on the disk.
    fn write(&mut self, block: usize) -> Option<()>;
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
            Error::TooBig => "dosya çok büyük",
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
    /// The block in the disk's buffer; 0 for none.
    loaded: usize,
    directory: File,
}

impl<D: Disk> Fs<D> {
    /// None means the disk does not hold this file system.
    pub fn mount(mut disk: D) -> Option<Fs<D>> {
        disk.read(0)?;
        let buffer = disk.buffer();
        if !buffer.starts_with(MAGIC) {
            return None;
        }
        // SAFETY: the buffer is aligned and long enough, and every bit pattern is a valid File.
        let directory = unsafe { *buffer.as_ptr().add(MAGIC.len()).cast::<File>() };
        Some(Fs { disk, loaded: 0, directory })
    }

    /// Calls `f` with every file's name and size.
    pub fn list(&mut self, mut f: impl FnMut(&[u8], usize)) -> Result<(), Error> {
        for id in 0..self.entries() {
            let entry = self.entry(id)?;
            if entry.name[0] != 0 {
                f(name(entry), entry.file.size);
            }
        }
        Ok(())
    }

    pub fn open(&mut self, name: &[u8]) -> Result<File, Error> {
        let id = self.find(name)?;
        Ok(self.entry(id)?.file)
    }

    /// The file's bytes from `offset` up to the end of that block.
    pub fn data(&mut self, file: File, offset: usize) -> Result<&[u8], Error> {
        let rest = file.size.checked_sub(offset).ok_or(Error::Disk)?;
        self.load(file.start + offset / BLOCK_SIZE)?;
        let data = &self.disk.buffer()[offset % BLOCK_SIZE..];
        Ok(&data[..rest.min(data.len())])
    }

    /// Creates the file or replaces its contents. `fill` gets each part's place in the file.
    pub fn write(
        &mut self,
        name: &[u8],
        size: usize,
        mut fill: impl FnMut(usize, &mut [u8]) -> Option<()>,
    ) -> Result<(), Error> {
        check(name)?;
        let id = match self.find(name) {
            Err(Error::NotFound) => match self.find_entry(b"")? {
                Some(id) => id,
                None => self.grow_directory()?,
            },
            found => found?,
        };
        let file = self.find_space(size)?;
        for offset in (0..size).step_by(BLOCK_SIZE) {
            self.loaded = 0;
            let buffer = self.disk.buffer();
            buffer.fill(0);
            fill(offset, &mut buffer[..(size - offset).min(BLOCK_SIZE)]).ok_or(Error::BadAddress)?;
            self.store(file.start + offset / BLOCK_SIZE)?;
        }
        self.set_entry(id, name, file)
    }

    pub fn remove(&mut self, name: &[u8]) -> Result<(), Error> {
        let id = self.find(name)?;
        self.set_entry(id, b"", File { start: 0, size: 0 })
    }

    /// Renames a file and replaces any file that has the new name.
    pub fn rename(&mut self, old: &[u8], new: &[u8]) -> Result<(), Error> {
        check(new)?;
        let id = self.find(old)?;
        let file = self.entry(id)?.file;
        let replaced = self.find_entry(new)?;
        self.set_entry(id, new, file)?;
        match replaced {
            Some(other) if other != id => self.set_entry(other, b"", File { start: 0, size: 0 }),
            _ => Ok(()),
        }
    }

    /// Moves the directory to a place twice as big and returns the first new entry.
    fn grow_directory(&mut self) -> Result<usize, Error> {
        let old = self.directory;
        let new = self.find_space(old.size * 2)?;
        for i in 0..new.end() - new.start {
            if old.start + i < old.end() {
                self.load(old.start + i)?;
            } else {
                self.disk.buffer().fill(0);
            }
            self.store(new.start + i)?;
        }
        self.load(0)?;
        // SAFETY: as in mount.
        unsafe { *self.disk.buffer().as_mut_ptr().add(MAGIC.len()).cast() = new };
        self.store(0)?;
        self.directory = new;
        Ok(old.size / size_of::<Entry>())
    }

    /// Finds the first free place for this many bytes.
    // shortcut: reads the whole directory at least twice; keep a list of free places when there are many files
    fn find_space(&mut self, size: usize) -> Result<File, Error> {
        let mut new = File { start: 1, size };
        // Counts the files in a row that are not in the way.
        let mut clear = 0;
        let mut id = 0;
        while clear <= self.entries() {
            // The directory takes a turn as if it were the last file.
            let other = if id == self.entries() { self.directory } else { self.entry(id)?.file };
            clear += 1;
            if other.size > 0 && new.start < other.end() && other.start < new.end() {
                new.start = other.end();
                clear = 0;
            }
            id = if id == self.entries() { 0 } else { id + 1 };
        }
        if size.div_ceil(BLOCK_SIZE) > self.disk.size().saturating_sub(new.start) {
            return Err(Error::Full);
        }
        Ok(new)
    }

    fn entries(&self) -> usize {
        self.directory.size / size_of::<Entry>()
    }

    fn find(&mut self, name: &[u8]) -> Result<usize, Error> {
        if name.is_empty() {
            return Err(Error::NotFound);
        }
        self.find_entry(name)?.ok_or(Error::NotFound)
    }

    /// Finds the entry with this name; the empty name finds a free one.
    fn find_entry(&mut self, wanted: &[u8]) -> Result<Option<usize>, Error> {
        for id in 0..self.entries() {
            if name(self.entry(id)?) == wanted {
                return Ok(Some(id));
            }
        }
        Ok(None)
    }

    /// Loads the entry's block and returns the entry inside it.
    fn entry(&mut self, id: usize) -> Result<&mut Entry, Error> {
        self.load(self.directory.start + id / ENTRIES_PER_BLOCK)?;
        // SAFETY: the buffer is aligned and holds this many entries; every bit pattern is valid.
        Ok(unsafe { &mut *self.disk.buffer().as_mut_ptr().cast::<Entry>().add(id % ENTRIES_PER_BLOCK) })
    }

    fn set_entry(&mut self, id: usize, name: &[u8], file: File) -> Result<(), Error> {
        let entry = self.entry(id)?;
        entry.name.fill(0);
        entry.name[..name.len()].copy_from_slice(name);
        entry.file = file;
        self.store(self.directory.start + id / ENTRIES_PER_BLOCK)
    }

    fn load(&mut self, block: usize) -> Result<(), Error> {
        if block == 0 || block != self.loaded {
            self.loaded = 0;
            self.disk.read(block).ok_or(Error::Disk)?;
            self.loaded = block;
        }
        Ok(())
    }

    fn store(&mut self, block: usize) -> Result<(), Error> {
        self.loaded = 0;
        self.disk.write(block).ok_or(Error::Disk)?;
        self.loaded = block;
        Ok(())
    }
}

fn name(entry: &Entry) -> &[u8] {
    entry.name.split(|&byte| byte == 0).next().unwrap_or(b"")
}

fn check(name: &[u8]) -> Result<(), Error> {
    if name.is_empty() || name.len() > NAME_SIZE || name.iter().any(|&byte| byte <= b' ' || byte == 0x7f) {
        return Err(Error::BadName);
    }
    Ok(())
}
