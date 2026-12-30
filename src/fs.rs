//! The file system. tools/mkdisk.rs and user/sys.rs use this same file, so it depends on nothing else.
//!
//! Block 0 holds the Root: where the directory is, and a spare place for it. A file is up to `PARTS` runs
//! of blocks, and whatever the directory does not mention is free. New data never touches old data. The
//! directory changes last: one entry in place, which is a single sector, or several entries at once in a
//! changed copy at the spare place, which block 0 then points to. So a crash leaves the old or the new state.
//!
//! The directory is one flat list: a file in a folder is called "a/b", and the folder itself is an empty
//! entry called "a/".

pub const BLOCK_SIZE: usize = 4096;
pub type Block = [u8; BLOCK_SIZE];

pub const MAGIC: &[u8; 16] = b"PELOS FS 4\0\0\0\0\0\0";

pub const NAME_SIZE: usize = 112;
const ENTRIES_PER_BLOCK: usize = BLOCK_SIZE / size_of::<Entry>();

/// How many pieces a file may be in.
const PARTS: usize = 14;

/// A directory entry. An empty name marks a free one. The numbers are little-endian.
#[repr(C)]
struct Entry {
    name: [u8; NAME_SIZE],
    rights: Rights,
    unused: [u8; 8],
    file: File,
}

const _: () = assert!(size_of::<Entry>() == 256 && size_of::<Root>() <= 512);

/// Who may do what with a file or folder.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Rights {
    /// The user's number.
    pub owner: u32,
    /// As in Unix, but there are no groups: 0o700 is for the owner and 0o007 for everybody else.
    pub mode: u32,
}

pub const READ: u32 = 4;
pub const WRITE: u32 = 2;
/// Starting a program, or using what is in a folder.
pub const ENTER: u32 = 1;
/// The program runs with the rights of its owner.
pub const AS_OWNER: u32 = 0o4000;
/// Marks a mode on the disk that was set. Without it, everybody may read and enter.
const IS_SET: u32 = 0o100000;

impl Rights {
    /// Whether the user may do all of `wanted`. User 0 may do everything.
    pub fn allow(&self, user: u32, wanted: u32) -> bool {
        let shift = if self.owner == user { 6 } else { 0 };
        user == 0 || self.mode >> shift & wanted == wanted
    }
}

/// A run of blocks.
#[repr(C)]
#[derive(Clone, Copy)]
struct Part {
    start: u32,
    len: u32,
}

/// Where a file's data is. Block 0 describes the directory in the same way.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct File {
    pub size: usize,
    /// When it last changed, in seconds since 1970, in local time.
    pub time: usize,
    parts: [Part; PARTS],
}

impl File {
    const EMPTY: File = File { size: 0, time: 0, parts: [Part { start: 0, len: 0 }; PARTS] };

    /// The place on the disk of the file's block with this number.
    fn block(&self, mut index: usize) -> Result<usize, Error> {
        for part in self.parts {
            if index < part.len as usize {
                return Ok(part.start as usize + index);
            }
            index -= part.len as usize;
        }
        Err(Error::Disk)
    }
}

/// The start of block 0.
#[repr(C)]
#[derive(Clone, Copy)]
struct Root {
    magic: [u8; 16],
    directory: File,
    spare: File,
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
    Denied,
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
            Error::Denied => "izin yok",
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
            InUse, NoMemory, NotProgram, Denied,
        ];
        all.into_iter().find(|error| error.code() == code).unwrap_or(Disk)
    }
}

pub struct Fs<D> {
    disk: D,
    /// The block in the disk's buffer; 0 for none.
    loaded: usize,
    root: Root,
    /// Whose rights count for what comes next.
    pub user: u32,
}

impl<D: Disk> Fs<D> {
    /// Makes an empty file system. Only tools on the host do this.
    #[cfg(not(target_os = "none"))]
    pub fn format(mut disk: D) -> Option<Fs<D>> {
        let place = |start| {
            let mut file = File { size: BLOCK_SIZE, ..File::EMPTY };
            file.parts[0] = Part { start, len: 1 };
            file
        };
        disk.buffer().fill(0);
        disk.write(1)?;
        let root = Root { magic: *MAGIC, directory: place(1), spare: place(2) };
        let mut fs = Fs { disk, loaded: 0, root, user: 0 };
        fs.store_root(root).ok()?;
        Some(fs)
    }

    /// None means the disk does not hold this file system.
    pub fn mount(mut disk: D) -> Option<Fs<D>> {
        disk.read(0)?;
        let buffer = disk.buffer();
        if !buffer.starts_with(MAGIC) {
            return None;
        }
        // SAFETY: the buffer is aligned and long enough, and every bit pattern is a valid Root.
        let root = unsafe { *buffer.as_ptr().cast::<Root>() };
        Some(Fs { disk, loaded: 0, root, user: 0 })
    }

    /// Calls `f` with the path and place of everything in a folder and in the folders inside it. The paths
    /// start in the folder; those of folders end with a slash. What the user may not see is left out.
    pub fn list(&mut self, folder: &Name, mut f: impl FnMut(&[u8], &File, Rights)) -> Result<(), Error> {
        if !self.has_folder(folder)? {
            return Err(Error::NoFolder);
        }
        self.check_folder(folder, READ)?;
        // The folder inside this one that was checked last. Its files mostly follow each other.
        let (mut inner, mut is_visible) = (*folder, true);
        for id in 0..self.entries() {
            if self.user != 0 {
                let path = self.entry(id)?.name;
                let path = path.split(|&byte| byte == 0).next().unwrap_or(b"");
                if !path.starts_with(folder.folder()) || path.len() == folder.len {
                    continue;
                }
                let parent = Name::new(&Name::ROOT, path)?.parent();
                if parent.folder() != inner.folder() {
                    (inner, is_visible) = (parent, self.check_folder(&parent, READ).is_ok());
                }
                if !is_visible {
                    continue;
                }
            }
            let entry = self.entry(id)?;
            if let Some(rest @ [_, ..]) = name(entry).strip_prefix(folder.folder()) {
                f(rest, &entry.file, entry.rights());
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

    /// Checks the user's rights in a folder, and that the way to it is open.
    pub fn check_folder(&mut self, folder: &Name, mut wanted: u32) -> Result<(), Error> {
        let mut folder = *folder;
        while self.user != 0 {
            let rights = match folder.len {
                0 => Rights { owner: 0, mode: 0o755 },
                _ => {
                    let id = self.find_entry(folder.folder())?.ok_or(Error::NoFolder)?;
                    self.entry(id)?.rights()
                }
            };
            if !rights.allow(self.user, wanted | ENTER) {
                return Err(Error::Denied);
            }
            if folder.len == 0 {
                break;
            }
            folder = folder.parent();
            wanted = ENTER;
        }
        Ok(())
    }

    pub fn rights(&mut self, name: &Name) -> Result<Rights, Error> {
        let id = self.find_any(name)?;
        Ok(self.entry(id)?.rights())
    }

    /// Only the owner may change the mode, and only user 0 the owner. None keeps what it is.
    pub fn set_rights(&mut self, name: &Name, owner: Option<u32>, mode: Option<u32>) -> Result<(), Error> {
        let id = self.find_any(name)?;
        let old = self.entry(id)?.rights();
        self.check_folder(&name.parent(), ENTER)?;
        if self.user != 0 && (self.user != old.owner || owner.is_some()) {
            return Err(Error::Denied);
        }
        // A new owner must not lend rights without knowing.
        let kept = if owner.is_some() { old.mode & !AS_OWNER } else { old.mode };
        let mode = mode.unwrap_or(kept) & 0o7777;
        self.entry(id)?.rights = Rights { owner: owner.unwrap_or(old.owner), mode: mode | IS_SET };
        self.store(self.loaded)
    }

    pub fn make_folder(&mut self, name: &Name, time: usize) -> Result<(), Error> {
        self.check_new(name)?;
        if self.find_entry(name.file())?.is_some() {
            return Err(Error::Exists);
        }
        if name.len > NAME_SIZE {
            return Err(Error::BadName);
        }
        self.check_folder(&name.parent(), WRITE)?;
        let id = self.free_entry()?;
        self.set_entry(id, name.folder(), File { time, ..File::EMPTY }, Rights { owner: self.user, mode: 0o755 })
    }

    /// Removes a folder, and what is in it only if `all` is set.
    pub fn remove_folder(&mut self, folder: &Name, all: bool) -> Result<(), Error> {
        let own = self.find_entry(folder.folder())?.filter(|_| folder.len > 0).ok_or(Error::NoFolder)?;
        self.check_folder(&folder.parent(), WRITE)?;
        if all {
            // Everything inside must be the user's to remove.
            for id in 0..self.entries() {
                let entry = self.entry(id)?;
                let (rights, name) = (entry.rights(), name(entry));
                if name.starts_with(folder.folder()) && name.ends_with(b"/") && !rights.allow(self.user, WRITE | ENTER) {
                    return Err(Error::Denied);
                }
            }
            return self.rewrite(0, |entry| {
                if name(entry).starts_with(folder.folder()) {
                    entry.clear();
                }
            });
        }
        for id in 0..self.entries() {
            if id != own && name(self.entry(id)?).starts_with(folder.folder()) {
                return Err(Error::NotEmpty);
            }
        }
        self.clear_entry(own)
    }

    /// Changes when a file or folder was last changed.
    pub fn set_time(&mut self, name: &Name, time: usize) -> Result<(), Error> {
        let id = self.find_any(name)?;
        let rights = self.entry(id)?.rights();
        self.check_folder(&name.parent(), ENTER)?;
        if rights.owner != self.user && !rights.allow(self.user, WRITE) {
            return Err(Error::Denied);
        }
        self.entry(id)?.file.time = time;
        self.store(self.loaded)
    }

    /// Finds a file for reading or, with ENTER, for starting it.
    pub fn open(&mut self, name: &Name, wanted: u32) -> Result<File, Error> {
        let id = self.find(name)?;
        self.check_folder(&name.parent(), ENTER)?;
        let user = self.user;
        let entry = self.entry(id)?;
        let rights = entry.rights();
        // What nobody may start is not a program, not even for user 0.
        let is_startable = wanted & ENTER == 0 || rights.mode & 0o111 != 0;
        if rights.allow(user, wanted) && is_startable { Ok(entry.file) } else { Err(Error::Denied) }
    }

    /// The file's bytes from `offset` up to the end of that block.
    pub fn data(&mut self, file: File, offset: usize) -> Result<&[u8], Error> {
        let rest = file.size.checked_sub(offset).ok_or(Error::Disk)?;
        self.load(file.block(offset / BLOCK_SIZE)?)?;
        let data = &self.disk.buffer()[offset % BLOCK_SIZE..];
        Ok(&data[..rest.min(data.len())])
    }

    /// Creates the file or replaces its contents. `fill` gets each part's place in the file.
    pub fn write(
        &mut self,
        name: &Name,
        size: usize,
        time: usize,
        mut fill: impl FnMut(usize, &mut [u8]) -> Option<()>,
    ) -> Result<(), Error> {
        self.check_new(name)?;
        let (id, rights) = match self.find_entry(name.file())? {
            Some(id) => {
                let mut rights = self.entry(id)?.rights();
                self.check_folder(&name.parent(), ENTER)?;
                if !rights.allow(self.user, WRITE) {
                    return Err(Error::Denied);
                }
                // Nobody may put another program under the owner's rights.
                if self.user != 0 {
                    rights.mode &= !AS_OWNER;
                }
                (id, rights)
            }
            None => {
                self.check_folder(&name.parent(), WRITE)?;
                (self.free_entry()?, Rights { owner: self.user, mode: 0o644 })
            }
        };
        let file = File { time, ..self.find_space(size)? };
        for offset in (0..size).step_by(BLOCK_SIZE) {
            self.loaded = 0;
            let buffer = self.disk.buffer();
            buffer.fill(0);
            fill(offset, &mut buffer[..(size - offset).min(BLOCK_SIZE)]).ok_or(Error::BadAddress)?;
            self.store(file.block(offset / BLOCK_SIZE)?)?;
        }
        self.set_entry(id, name.file(), file, rights)
    }

    pub fn remove(&mut self, name: &Name) -> Result<(), Error> {
        let id = self.find(name)?;
        self.check_folder(&name.parent(), WRITE)?;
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
        self.check_folder(&old.parent(), WRITE)?;
        self.check_folder(&new.parent(), WRITE)?;
        let replaced = self.find_entry(new.file())?;
        let id = match self.find(old) {
            Err(Error::IsFolder) if replaced.is_some() => return Err(Error::Exists),
            Err(Error::IsFolder) => return self.rename_folder(old, &new),
            found => found?,
        };
        match replaced {
            Some(other) if other != id => self.rewrite(0, |entry| {
                if name(entry) == old.file() {
                    set_name(entry, new.file());
                } else if name(entry) == new.file() {
                    entry.clear();
                }
            }),
            _ => {
                set_name(self.entry(id)?, new.file());
                self.store(self.loaded)
            }
        }
    }

    fn rename_folder(&mut self, old: &Name, new: &Name) -> Result<(), Error> {
        let start = new.folder();
        if start.starts_with(old.folder()) {
            return Err(Error::BadName);
        }
        for id in 0..self.entries() {
            if let Some(rest) = name(self.entry(id)?).strip_prefix(old.folder())
                && start.len() + rest.len() > NAME_SIZE
            {
                return Err(Error::BadName);
            }
        }
        self.rewrite(0, |entry| {
            let copy = entry.name;
            if name(entry).starts_with(old.folder()) {
                set_name(entry, start);
                let len = NAME_SIZE - usize::max(start.len(), old.len);
                entry.name[start.len()..][..len].copy_from_slice(&copy[old.len..][..len]);
            }
        })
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
            None => {
                let first = self.entries();
                self.rewrite(self.root.directory.size * 2, |_| ())?;
                // The next change of several entries must not need space: it may be an rm on a full disk.
                self.reserve(self.root.directory.size)?;
                Ok(first)
            }
        }
    }

    /// Changes any number of entries at once, in a copy of the directory of at least this size.
    fn rewrite(&mut self, size: usize, mut change: impl FnMut(&mut Entry)) -> Result<(), Error> {
        let old = self.root.directory;
        self.reserve(size.max(old.size))?;
        let new = self.root.spare;
        for i in 0..new.size / BLOCK_SIZE {
            if i < old.size / BLOCK_SIZE {
                for id in 0..ENTRIES_PER_BLOCK {
                    change(self.entry(i * ENTRIES_PER_BLOCK + id)?);
                }
            } else {
                self.disk.buffer().fill(0);
            }
            self.store(new.block(i)?)?;
        }
        self.store_root(Root { directory: new, spare: old, ..self.root })
    }

    /// Makes sure that the spare place has this size.
    fn reserve(&mut self, size: usize) -> Result<(), Error> {
        if self.root.spare.size < size {
            let spare = self.find_space(size)?;
            self.store_root(Root { spare, ..self.root })?;
        }
        Ok(())
    }

    fn store_root(&mut self, root: Root) -> Result<(), Error> {
        let buffer = self.disk.buffer();
        buffer.fill(0);
        // SAFETY: as in mount.
        unsafe { *buffer.as_mut_ptr().cast() = root };
        self.store(0)?;
        self.root = root;
        Ok(())
    }

    /// Finds free space for this many bytes: the first unbroken place, or else the biggest pieces.
    // shortcut: reads the whole directory at least twice; keep a list of free places when there are many files
    fn find_space(&mut self, size: usize) -> Result<File, Error> {
        let mut rest = size.div_ceil(BLOCK_SIZE);
        let end = self.disk.size().min(u32::MAX as usize);
        if rest > end {
            return Err(Error::Full);
        }
        let mut file = File { size, ..File::EMPTY };
        let mut start = self.next_free(1, rest)?;
        if start + rest <= end {
            file.parts[0] = Part { start: start as u32, len: rest as u32 };
            return Ok(file);
        }
        start = self.next_free(1, 1)?;
        while start < end {
            // The place goes on up to the next file.
            let mut stop = end;
            for id in 0..self.entries() + 2 {
                for part in self.file(id)?.parts {
                    if part.len > 0 && part.start as usize > start {
                        stop = stop.min(part.start as usize);
                    }
                }
            }
            // The biggest ones stay, in order.
            let mut part = Part { start: start as u32, len: (stop - start) as u32 };
            for other in &mut file.parts {
                if part.len > other.len {
                    core::mem::swap(&mut part, other);
                }
            }
            start = self.next_free(stop, 1)?;
        }
        for part in &mut file.parts {
            part.len = part.len.min(rest as u32);
            rest -= part.len as usize;
        }
        if rest > 0 { Err(Error::Full) } else { Ok(file) }
    }

    /// The first place from `start` on where this many blocks are free. It may be past the end of the disk.
    fn next_free(&mut self, mut start: usize, len: usize) -> Result<usize, Error> {
        // Counts the files in a row that are not in the way.
        let mut clear = 0;
        let mut id = 0;
        while clear < self.entries() + 2 {
            clear += 1;
            for part in self.file(id)?.parts {
                let (other, end) = (part.start as usize, part.start as usize + part.len as usize);
                if part.len > 0 && start < end && other < start + len {
                    start = end;
                    clear = 0;
                }
            }
            id = (id + 1) % (self.entries() + 2);
        }
        Ok(start)
    }

    /// The file of an entry. The two places of the directory count as the last files.
    fn file(&mut self, id: usize) -> Result<File, Error> {
        match id.checked_sub(self.entries()) {
            None => Ok(self.entry(id)?.file),
            Some(0) => Ok(self.root.directory),
            Some(_) => Ok(self.root.spare),
        }
    }

    fn entries(&self) -> usize {
        self.root.directory.size / size_of::<Entry>()
    }

    /// Finds a file.
    fn find(&mut self, name: &Name) -> Result<usize, Error> {
        if self.has_folder(name)? {
            return Err(Error::IsFolder);
        }
        self.find_entry(name.file())?.ok_or(Error::NotFound)
    }

    /// Finds a file or folder.
    fn find_any(&mut self, name: &Name) -> Result<usize, Error> {
        match self.find(name) {
            Err(Error::IsFolder) => self.find_entry(name.folder())?.filter(|_| name.len > 0).ok_or(Error::IsFolder),
            found => found,
        }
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
        self.load(self.root.directory.block(id / ENTRIES_PER_BLOCK)?)?;
        // SAFETY: the buffer is aligned and holds this many entries; every bit pattern is valid.
        Ok(unsafe { &mut *self.disk.buffer().as_mut_ptr().cast::<Entry>().add(id % ENTRIES_PER_BLOCK) })
    }

    fn set_entry(&mut self, id: usize, name: &[u8], file: File, rights: Rights) -> Result<(), Error> {
        let entry = self.entry(id)?;
        set_name(entry, name);
        entry.file = file;
        entry.rights = Rights { mode: rights.mode | IS_SET, ..rights };
        self.store(self.loaded)
    }

    fn clear_entry(&mut self, id: usize) -> Result<(), Error> {
        self.entry(id)?.clear();
        self.store(self.loaded)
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

impl Entry {
    fn rights(&self) -> Rights {
        let mode = if self.rights.mode & IS_SET == 0 { 0o755 } else { self.rights.mode & 0o7777 };
        Rights { mode, ..self.rights }
    }

    fn clear(&mut self) {
        *self = Entry { name: [0; NAME_SIZE], rights: Rights { owner: 0, mode: 0 }, unused: [0; 8], file: File::EMPTY };
    }
}

fn set_name(entry: &mut Entry, name: &[u8]) {
    entry.name.fill(0);
    entry.name[..name.len()].copy_from_slice(name);
}
