//! Runs on the host: mkdisk IMAGE FILE... creates the disk image if it is missing and copies the
//! files into it, programs into its folder /bin. Other files already on the disk stay.

use std::env;
use std::fs::{self as host, File};
use std::os::unix::fs::FileExt;
use std::path::Path;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

#[allow(dead_code)] // the kernel uses the rest
#[path = "../src/fs.rs"]
mod fs;

/// An image at least grows to this size. It is sparse: only what is written takes space.
const DEFAULT_SIZE: u64 = 1 << 30;

const ELF: &[u8] = b"\x7fELF";

#[repr(align(8))]
struct Buffer(fs::Block);

struct Image {
    file: File,
    buffer: Buffer,
}

impl fs::Disk for Image {
    fn size(&self) -> usize {
        self.file.metadata().unwrap().len() as usize / fs::BLOCK_SIZE
    }

    fn buffer(&mut self) -> &mut fs::Block {
        &mut self.buffer.0
    }

    fn read(&mut self, block: usize) -> Option<()> {
        self.file.read_exact_at(&mut self.buffer.0, (block * fs::BLOCK_SIZE) as u64).ok()
    }

    fn write(&mut self, block: usize) -> Option<()> {
        self.file.write_all_at(&self.buffer.0, (block * fs::BLOCK_SIZE) as u64).ok()
    }
}

fn main() {
    let mut args = env::args().skip(1);
    let image = args.next().expect("usage: mkdisk IMAGE FILE...");
    let mut files = vec![];
    let mut size = DEFAULT_SIZE;
    let mut version = 0;
    if let Some((old_version, old)) = read_old(&image) {
        version = old_version;
        size = size.max(host::metadata(&image).unwrap().len());
        files = old;
        let backup = format!("{image}.v{version}");
        assert!(!Path::new(&backup).exists(), "{backup} is in the way");
        host::rename(&image, &backup).unwrap();
        println!("{image}: {} files move to the new format; the old disk stays as {backup}", files.len());
    }
    let is_new = !Path::new(&image).exists();
    let file = File::options().read(true).write(true).create(true).truncate(false).open(&image).unwrap();
    if file.metadata().unwrap().len() < size {
        file.set_len(size).unwrap();
    }
    let disk = Image { file, buffer: Buffer([0; fs::BLOCK_SIZE]) };
    let disk = if is_new { fs::Fs::format(disk) } else { fs::Fs::mount(disk) };
    let mut disk = disk.unwrap_or_else(|| panic!("{image} is not a disk of this system"));
    let new_files = args.len();
    for path in args {
        let name = Path::new(&path).file_name().unwrap().to_str().unwrap();
        files.push((name.as_bytes().to_vec(), host::read(&path).unwrap()));
    }
    let time = local_time();
    let root = fs::Name::ROOT;
    let bin = fs::Name::new(&root, b"bin").unwrap();
    if !disk.has_folder(&bin).unwrap() {
        disk.make_folder(&bin, time).unwrap_or_else(|e| panic!("bin: {}", e.text()));
    }
    let moved = files.len() - new_files;
    for (i, (name, data)) in files.into_iter().enumerate() {
        // Version 3 already had folders, so everything stays where it is.
        let keeps_place = version == 3 && i < moved;
        if name.ends_with(b"/") {
            let folder = fs::Name::new(&root, &name).unwrap();
            if !disk.has_folder(&folder).unwrap() {
                disk.make_folder(&folder, time).unwrap_or_else(|e| panic!("{}", e.text()));
            }
            continue;
        }
        let is_program = !keeps_place && data.starts_with(ELF);
        let fill = |offset: usize, part: &mut [u8]| {
            part.copy_from_slice(&data[offset..offset + part.len()]);
            Some(())
        };
        fs::Name::new(if is_program { &bin } else { &root }, &name)
            .and_then(|name| disk.write(&name, data.len(), time, fill))
            .unwrap_or_else(|e| panic!("{}: {}", String::from_utf8_lossy(&name), e.text()));
        if is_program || data.starts_with(ELF) {
            // These two ask for a password and then need more rights than who started them.
            let mode = if is_program && [&b"su"[..], b"passwd"].contains(&&name[..]) { fs::AS_OWNER | 0o755 } else { 0o755 };
            let folder = if is_program { &bin } else { &root };
            disk.set_rights(&fs::Name::new(folder, &name).unwrap(), Some(0), Some(mode)).unwrap();
        }
        // Programs used to be in the root. A file of the user's with the same name stays.
        let old = fs::Name::new(&root, &name).unwrap();
        if is_program
            && let Ok(file) = disk.open(&old, 0)
            && disk.data(file, 0).unwrap().starts_with(ELF)
        {
            disk.remove(&old).unwrap();
        }
    }
}

/// Reads the files of a disk in an older format. Version 1 had 64 fixed places of 64 KB; since
/// version 2 there is a directory, first with blocks of 512 bytes and then of 4096.
fn read_old(image: &str) -> Option<(u8, Vec<(Vec<u8>, Vec<u8>)>)> {
    let disk = File::open(image).ok()?;
    let read = |at: usize, len: usize| {
        let mut data = vec![0; len];
        disk.read_exact_at(&mut data, at as u64).unwrap();
        data
    };
    let number = |data: &[u8]| data.iter().rev().fold(0, |number, &byte| number << 8 | byte as usize);
    let name = |entry: &[u8]| entry.split(|&byte| byte == 0).next().unwrap().to_vec();
    let start = read(0, 32);
    let version = *start.strip_prefix(b"PELOS FS ")?.first()?;
    let mut files = vec![];
    match version {
        b'1' => {
            for (i, entry) in read(512, 64 * 64).chunks(64).enumerate() {
                files.push((name(&entry[..56]), read((9 + i * 128) * 512, number(&entry[56..60]))));
            }
        }
        b'2' | b'3' => {
            let block = if version == b'2' { 512 } else { 4096 };
            for entry in read(number(&start[16..24]) * block, number(&start[24..32])).chunks(128) {
                files.push((name(&entry[..112]), read(number(&entry[112..120]) * block, number(&entry[120..]))));
            }
        }
        _ => return None,
    }
    files.retain(|(name, _)| !name.is_empty());
    // Folders come before what is in them.
    files.sort();
    Some((version - b'0', files))
}

/// Seconds since 1970 in local time, like the clock QEMU shows to the system.
fn local_time() -> usize {
    let zone = Command::new("date").arg("+%z").output().unwrap().stdout;
    let zone: i64 = String::from_utf8(zone).unwrap().trim().parse().unwrap(); // +0330 is 3 hours and 30 minutes
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() as i64;
    (now + (zone / 100 * 60 + zone % 100) * 60) as usize
}
