//! Runs on the host: mkdisk IMAGE FILE... creates the disk image if it is missing and copies the
//! files into it. Other files already on the disk stay.

use std::env;
use std::fs::{self as host, File};
use std::os::unix::fs::FileExt;
use std::path::Path;

#[allow(dead_code)] // the kernel uses the rest
#[path = "../src/fs.rs"]
mod fs;

struct Image {
    file: File,
    buffer: fs::Sector,
}

impl fs::Disk for Image {
    fn buffer(&mut self) -> &mut fs::Sector {
        &mut self.buffer
    }

    fn read(&mut self, sector: usize) -> Option<()> {
        self.file.read_exact_at(&mut self.buffer, (sector * fs::SECTOR_SIZE) as u64).ok()
    }

    fn write(&mut self, sector: usize) -> Option<()> {
        self.file.write_all_at(&self.buffer, (sector * fs::SECTOR_SIZE) as u64).ok()
    }
}

fn main() {
    let mut args = env::args().skip(1);
    let image = args.next().expect("usage: mkdisk IMAGE FILE...");
    if !Path::new(&image).exists() {
        let file = File::create_new(&image).unwrap();
        file.set_len(fs::DISK_SIZE as u64).unwrap();
        file.write_all_at(fs::MAGIC, 0).unwrap();
    }
    let file = File::options().read(true).write(true).open(&image).unwrap();
    let mut disk = fs::Fs::mount(Image { file, buffer: [0; fs::SECTOR_SIZE] }).unwrap_or_else(|| panic!("{image} is not a disk of this system"));
    for path in args {
        let name = Path::new(&path).file_name().unwrap().to_str().unwrap();
        disk.write(name.as_bytes(), &host::read(&path).unwrap()).unwrap_or_else(|e| panic!("{name}: {}", e.text()));
    }
}
