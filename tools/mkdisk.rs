//! Runs on the host: mkdisk IMAGE FILE... creates the disk image if it is missing and copies the
//! files into it. Other files already on the disk stay.

use std::env;
use std::fs::{self as host, File};
use std::os::unix::fs::FileExt;
use std::path::Path;

#[allow(dead_code)] // the kernel uses the rest
#[path = "../src/fs.rs"]
mod fs;

impl fs::Disk for File {
    fn read(&mut self, sector: usize, data: &mut fs::Sector) -> Option<()> {
        self.read_exact_at(data, (sector * fs::SECTOR_SIZE) as u64).ok()
    }

    fn write(&mut self, sector: usize, data: &fs::Sector) -> Option<()> {
        self.write_all_at(data, (sector * fs::SECTOR_SIZE) as u64).ok()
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
    let disk = File::options().read(true).write(true).open(&image).unwrap();
    let mut disk = fs::Fs::mount(disk).unwrap_or_else(|| panic!("{image} is not a disk of this system"));
    for path in args {
        let name = Path::new(&path).file_name().unwrap().to_str().unwrap();
        disk.write(name.as_bytes(), &host::read(&path).unwrap()).unwrap_or_else(|e| panic!("{name}: {}", e.text()));
    }
}
