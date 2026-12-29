//! The file system. tools/mkdisk.rs and user/sys.rs use this same file, so it depends on nothing else.
//!
//! Block 0 holds MAGIC and the place of the directory. A file is one unbroken run of blocks, and
//! whatever the directory does not mention is free. New data never touches old data: the directory
//! changes last, in one block, so after a crash a file is either the old or the new one.
//!
//! The directory is one flat list: a file in a folder is called "a/b", and the folder itself is an empty
//! entry called "a/".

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

/// A full path without the first slash, but with one at the end. The root is empty.
#[derive(Clone, Copy)]
pub struct Name {
    bytes: [u8; NAME_SIZE + 1],
    len: usize,
}

impl Name {
    pub const ROOT: Name = Name { bytes: [0; NAME_SIZE + 1], len: 0 };

    /// Follows a path that starts in `folder`, or in the root if it starts with a slash.
    pub fn new(folder: &Name, path: &[u8]) -> Result<Name, Error> {
        if path.is_empty() {
            return Err(Error::BadName);
        }
        let mut name = if path[0] == b'/' { Name::ROOT } else { *folder };
        for part in path.split(|&byte| byte == b'/') {
            match part {
                b"" | b"." => {}
                b".." => name = name.parent(),
                _ => {
                    let end = name.len + part.len();
                    let place = name.bytes.get_mut(name.len..=end).ok_or(Error::BadName)?;
                    place[..part.len()].copy_from_slice(part);
                    place[part.len()] = b'/';
                    name.len = end + 1;
                }
            }
        }
        Ok(name)
    }

    /// What a file with this path is called on the disk.
    pub fn file(&self) -> &[u8] {
        &self.bytes[..self.len.saturating_sub(1)]
    }

    /// What a folder with this path is called on the disk. Everything in it starts with this.
    pub fn folder(&self) -> &[u8] {
        &self.bytes[..self.len]
    }

    /// The path without its folders.
    pub fn last(&self) -> &[u8] {
        &self.file()[self.parent().len..]
    }

    fn parent(&self) -> Name {
        let len = self.file().iter().rposition(|&byte| byte == b'/').map_or(0, |i| i + 1);
        Name { len, ..*self }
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
    IsFolder,
    NoFolder,
    Exists,
    NotEmpty,
    InUse,
    NoMemory,
    NotProgram,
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
            Error::IsFolder => "bu bir klasör",
            Error::NoFolder => "böyle bir klasör yok",
            Error::Exists => "bu adda bir dosya var",
            Error::NotEmpty => "klasör boş değil",
            Error::InUse => "içinde bulunduğun klasör",
            Error::NoMemory => "bellek dolu",
            Error::NotProgram => "yüklenemedi: dosya bozuk ya da bellek dolu",
        }
    }

    /// How system calls return this error.
    pub fn code(self) -> isize {
        -1 - self as isize
    }

    pub fn from_code(code: isize) -> Error {
        use Error::*;
        let all = [
            NotFound, BadName, TooBig, Full, Disk, NoDisk, BadAddress, NoNetwork, IsFolder, NoFolder, Exists, NotEmpty,
            InUse, NoMemory, NotProgram,
        ];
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

    /// Calls `f` with the path and size of everything in a folder and in the folders inside it. The paths
    /// start in the folder; those of folders end with a slash.
    pub fn list(&mut self, folder: &Name, mut f: impl FnMut(&[u8], usize)) -> Result<(), Error> {
        if !self.has_folder(folder)? {
            return Err(Error::NoFolder);
        }
        for id in 0..self.entries() {
            let entry = self.entry(id)?;
            if let Some(rest @ [_, ..]) = name(entry).strip_prefix(folder.folder()) {
                f(rest, entry.file.size);
            }
        }
        Ok(())
    }

    /// The size of the disk in bytes.
    pub fn size(&self) -> usize {
        self.disk.size() * BLOCK_SIZE
    }

    pub fn has_folder(&mut self, name: &Name) -> Result<bool, Error> {
        Ok(name.len == 0 || self.find_entry(name.folder())?.is_some())
    }

    pub fn make_folder(&mut self, name: &Name) -> Result<(), Error> {
        self.check_new(name)?;
        if self.find_entry(name.file())?.is_some() {
            return Err(Error::Exists);
        }
        if name.len > NAME_SIZE {
            return Err(Error::BadName);
        }
        let id = self.free_entry()?;
        self.set_entry(id, name.folder(), File { start: 0, size: 0 })
    }

    /// Removes a folder, and what is in it only if `all` is set.
    pub fn remove_folder(&mut self, folder: &Name, all: bool) -> Result<(), Error> {
        let own = self.find_entry(folder.folder())?.filter(|_| folder.len > 0).ok_or(Error::NoFolder)?;
        for id in 0..self.entries() {
            if id != own && name(self.entry(id)?).starts_with(folder.folder()) {
                if !all {
                    return Err(Error::NotEmpty);
                }
                self.clear_entry(id)?;
            }
        }
        // Last, so that after a crash the folder is still there to be removed again.
        self.clear_entry(own)
    }

    pub fn open(&mut self, name: &Name) -> Result<File, Error> {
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
        name: &Name,
        size: usize,
        mut fill: impl FnMut(usize, &mut [u8]) -> Option<()>,
    ) -> Result<(), Error> {
        self.check_new(name)?;
        let id = match self.find_entry(name.file())? {
            Some(id) => id,
            None => self.free_entry()?,
        };
        let file = self.find_space(size)?;
        for offset in (0..size).step_by(BLOCK_SIZE) {
            self.loaded = 0;
            let buffer = self.disk.buffer();
            buffer.fill(0);
            fill(offset, &mut buffer[..(size - offset).min(BLOCK_SIZE)]).ok_or(Error::BadAddress)?;
            self.store(file.start + offset / BLOCK_SIZE)?;
        }
        self.set_entry(id, name.file(), file)
    }

    pub fn remove(&mut self, name: &Name) -> Result<(), Error> {
        let id = self.find(name)?;
        self.clear_entry(id)
    }

    /// Renames a file or folder, or moves it into `new` if that is a folder. A file replaces any file
    /// that has the new name.
    pub fn rename(&mut self, old: &Name, new: &Name) -> Result<(), Error> {
        let mut new = *new;
        if self.has_folder(&new)? {
            new = Name::new(&new, old.last())?;
        }
        self.check_new(&new)?;
        let replaced = self.find_entry(new.file())?;
        let id = match self.find(old) {
            Err(Error::IsFolder) if replaced.is_some() => return Err(Error::Exists),
            Err(Error::IsFolder) => return self.rename_folder(old, &new),
            found => found?,
        };
        let file = self.entry(id)?.file;
        self.set_entry(id, new.file(), file)?;
        match replaced {
            Some(other) if other != id => self.clear_entry(other),
            _ => Ok(()),
        }
    }

    // shortcut: a crash in the middle leaves part of the files under the old name; needs a log to prevent
    fn rename_folder(&mut self, old: &Name, new: &Name) -> Result<(), Error> {
        let start = new.folder();
        if start.starts_with(old.folder()) {
            return Err(Error::BadName);
        }
        // The first round only checks that every new name fits.
        for is_real in [false, true] {
            for id in 0..self.entries() {
                let entry = self.entry(id)?;
                let Some(rest) = name(entry).strip_prefix(old.folder()) else { continue };
                let mut moved = [0; NAME_SIZE];
                let moved = moved.get_mut(..start.len() + rest.len()).ok_or(Error::BadName)?;
                moved[..start.len()].copy_from_slice(start);
                moved[start.len()..].copy_from_slice(rest);
                let file = entry.file;
                if is_real {
                    self.set_entry(id, moved, file)?;
                }
            }
        }
        Ok(())
    }

    /// Checks that a file or folder may get this name.
    fn check_new(&mut self, name: &Name) -> Result<(), Error> {
        if name.file().iter().any(|&byte| byte <= b' ' || byte == 0x7f) {
            return Err(Error::BadName);
        }
        if self.has_folder(name)? {
            return Err(Error::IsFolder);
        }
        if !self.has_folder(&name.parent())? {
            return Err(Error::NoFolder);
        }
        Ok(())
    }

    fn free_entry(&mut self) -> Result<usize, Error> {
        match self.find_entry(b"")? {
            Some(id) => Ok(id),
            None => self.grow_directory(),
        }
    }

    fn clear_entry(&mut self, id: usize) -> Result<(), Error> {
        self.set_entry(id, b"", File { start: 0, size: 0 })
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

    /// Finds a file.
    fn find(&mut self, name: &Name) -> Result<usize, Error> {
        if self.has_folder(name)? {
            return Err(Error::IsFolder);
        }
        self.find_entry(name.file())?.ok_or(Error::NotFound)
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
