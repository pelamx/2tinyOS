//! Runs on the host: mkdisk IMAGE FILE... creates the disk image if it is missing and copies the
//! files into it, programs into its folder /bin. Other files already on the disk stay.

use std::env;
use std::fs::{self as host, File};
use std::os::unix::fs::FileExt;
use std::path::Path;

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
    if let Some((version, old)) = read_old(&image) {
        files = old;
        let backup = format!("{image}.v{version}");
        assert!(!Path::new(&backup).exists(), "{backup} is in the way");
        host::rename(&image, &backup).unwrap();
        println!("{image}: {} files move to the new format; the old disk stays as {backup}", files.len());
    }
    let is_new = !Path::new(&image).exists();
    let file = File::options().read(true).write(true).create(true).truncate(false).open(&image).unwrap();
    if is_new {
        // The directory starts with one empty block, block 1.
        let start = [fs::MAGIC.as_slice(), &1u64.to_le_bytes(), &(fs::BLOCK_SIZE as u64).to_le_bytes()].concat();
        file.write_all_at(&start, 0).unwrap();
    }
    if file.metadata().unwrap().len() < DEFAULT_SIZE {
        file.set_len(DEFAULT_SIZE).unwrap();
    }
    let disk = Image { file, buffer: Buffer([0; fs::BLOCK_SIZE]) };
    let mut disk = fs::Fs::mount(disk).unwrap_or_else(|| panic!("{image} is not a disk of this system"));
    for path in args {
        let name = Path::new(&path).file_name().unwrap().to_str().unwrap();
        files.push((name.as_bytes().to_vec(), host::read(&path).unwrap()));
    }
    let root = fs::Name::ROOT;
    let bin = fs::Name::new(&root, b"bin").unwrap();
    if !disk.has_folder(&bin).unwrap() {
        disk.make_folder(&bin).unwrap_or_else(|e| panic!("bin: {}", e.text()));
    }
    for (name, data) in files {
        let is_program = data.starts_with(ELF);
        let fill = |offset: usize, part: &mut [u8]| {
            part.copy_from_slice(&data[offset..offset + part.len()]);
            Some(())
        };
        fs::Name::new(if is_program { &bin } else { &root }, &name)
            .and_then(|name| disk.write(&name, data.len(), fill))
            .unwrap_or_else(|e| panic!("{}: {}", String::from_utf8_lossy(&name), e.text()));
        // Programs used to be in the root. A file of the user's with the same name stays.
        let old = fs::Name::new(&root, &name).unwrap();
        if is_program
            && let Ok(file) = disk.open(&old)
            && disk.data(file, 0).unwrap().starts_with(ELF)
        {
            disk.remove(&old).unwrap();
        }
    }
}

/// Reads the files of a disk in an older format. Version 1 had 64 fixed places of 64 KB; version 2 was
/// like today's with blocks of 512 bytes.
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
        b'2' => {
            for entry in read(number(&start[16..24]) * 512, number(&start[24..32])).chunks(128) {
                files.push((name(&entry[..112]), read(number(&entry[112..120]) * 512, number(&entry[120..]))));
            }
        }
        _ => return None,
    }
    files.retain(|(name, _)| !name.is_empty());
    Some((version - b'0', files))
}
