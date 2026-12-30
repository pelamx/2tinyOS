//! Runs on the host: tests the file system on a small disk in memory. Random changes must have the same
//! result as in a simple list, and a crash at any write must leave the state before or after the change.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

#[allow(dead_code)] // the kernel uses the rest
#[path = "../src/fs.rs"]
mod fs;

use fs::{BLOCK_SIZE, Block, Error, Fs, Name};

const BLOCKS: usize = 120;

#[repr(align(8))]
struct Buffer(Block);

struct Ram {
    blocks: Rc<RefCell<Vec<Block>>>,
    buffer: Buffer,
    /// How many writes still work, and how many sectors of the next one.
    left: usize,
    sectors: usize,
}

impl Ram {
    fn new(blocks: &Rc<RefCell<Vec<Block>>>, left: usize, sectors: usize) -> Ram {
        Ram { blocks: blocks.clone(), buffer: Buffer([0; BLOCK_SIZE]), left, sectors }
    }
}

impl fs::Disk for Ram {
    fn size(&self) -> usize {
        BLOCKS
    }

    fn buffer(&mut self) -> &mut Block {
        &mut self.buffer.0
    }

    fn read(&mut self, block: usize) -> Option<()> {
        self.buffer.0 = *self.blocks.borrow().get(block)?;
        Some(())
    }

    fn write(&mut self, block: usize) -> Option<()> {
        let len = if self.left == 0 { std::mem::take(&mut self.sectors) * 512 } else { BLOCK_SIZE };
        self.blocks.borrow_mut().get_mut(block)?[..len].copy_from_slice(&self.buffer.0[..len]);
        self.left = self.left.checked_sub(1)?;
        Some(())
    }
}

/// Files with their contents and time; folders end with a slash.
type State = BTreeMap<String, (Vec<u8>, usize)>;

#[derive(Clone, Debug)]
enum Change {
    Write(String, Vec<u8>, usize),
    MakeFolder(String, usize),
    Remove(String),
    RemoveFolder(String, bool),
    Rename(String, String),
    SetTime(String, usize),
}

fn name(text: &str) -> Name {
    Name::new(&Name::ROOT, text.as_bytes()).unwrap()
}

fn run(fs: &mut Fs<Ram>, change: &Change) -> Result<(), Error> {
    match change {
        Change::Write(path, data, time) => fs.write(&name(path), data.len(), *time, |offset, part| {
            part.copy_from_slice(&data[offset..][..part.len()]);
            Some(())
        }),
        Change::MakeFolder(path, time) => fs.make_folder(&name(path), *time),
        Change::Remove(path) => fs.remove(&name(path)),
        Change::RemoveFolder(path, all) => fs.remove_folder(&name(path), *all),
        Change::Rename(old, new) => fs.rename(&name(old), &name(new)),
        Change::SetTime(path, time) => fs.set_time(&name(path), *time),
    }
}

/// What the state must be after a change that worked.
fn expect(state: &State, change: &Change) -> State {
    let mut state = state.clone();
    match change.clone() {
        Change::Write(path, data, time) => drop(state.insert(path, (data, time))),
        Change::MakeFolder(path, time) => drop(state.insert(path + "/", (vec![], time))),
        Change::Remove(path) => drop(state.remove(&path)),
        Change::RemoveFolder(path, _) => state.retain(|name, _| !name.starts_with(&(path.clone() + "/"))),
        Change::Rename(old, mut new) => {
            if state.contains_key(&(new.clone() + "/")) {
                new = new + "/" + old.rsplit('/').next().unwrap();
            }
            if let Some(file) = state.remove(&old) {
                state.insert(new, file);
            } else {
                let (old, new) = (old + "/", new + "/");
                let moved = |name: String| name.strip_prefix(&old).map(|rest| new.clone() + rest).unwrap_or(name);
                state = state.into_iter().map(|(name, file)| (moved(name), file)).collect();
            }
        }
        Change::SetTime(path, time) => {
            let is_file = state.contains_key(&path);
            state.get_mut(&if is_file { path } else { path + "/" }).unwrap().1 = time;
        }
    }
    state
}

fn read(fs: &mut Fs<Ram>) -> State {
    let mut state = State::new();
    fs.list(&Name::ROOT, |path, file, _| {
        let path = String::from_utf8(path.to_vec()).unwrap();
        assert!(state.insert(path, (vec![0; file.size], file.time)).is_none(), "a name is there twice");
    })
    .unwrap();
    for (path, (data, _)) in &mut state {
        if !path.ends_with('/') {
            let file = fs.open(&name(path), fs::READ).unwrap();
            let mut done = 0;
            while done < data.len() {
                let part = fs.data(file, done).unwrap();
                data[done..][..part.len()].copy_from_slice(part);
                done += part.len();
            }
        }
    }
    state
}

/// A file must fit when the free space is in several places.
fn test_pieces() {
    let blocks = Rc::new(RefCell::new(vec![[0; BLOCK_SIZE]; BLOCKS]));
    let mut fs = Fs::format(Ram::new(&blocks, usize::MAX, 0)).unwrap();
    let write = |fs: &mut Fs<Ram>, path: &str, len: usize| {
        let data = (0..len * BLOCK_SIZE).map(|i| (i / 1000) as u8).collect();
        run(fs, &Change::Write(path.into(), data, 0))
    };
    let count = (0..).take_while(|i| write(&mut fs, &format!("f{i}"), 1).is_ok()).count();
    assert!(count > 90, "only {count} files fit");
    for i in 0..10 {
        fs.remove(&name(&format!("f{}", i * 2))).unwrap();
    }
    assert_eq!(write(&mut fs, "big", 11), Err(Error::Full));
    assert_eq!(write(&mut fs, "big", 10), Ok(()));
    assert!(read(&mut fs)["big"].0.iter().enumerate().all(|(i, &byte)| byte == (i / 1000) as u8));
    // Even on a full disk everything can be removed at once.
    fs.make_folder(&name("a"), 0).unwrap();
    fs.rename(&name("f1"), &name("a")).unwrap();
    fs.remove_folder(&name("a"), true).unwrap();
}

fn test_rights() {
    let blocks = Rc::new(RefCell::new(vec![[0; BLOCK_SIZE]; BLOCKS]));
    let mut fs = Fs::format(Ram::new(&blocks, usize::MAX, 0)).unwrap();
    let folder = |path: &str| Change::MakeFolder(path.into(), 0);
    let write = |path: &str| Change::Write(path.into(), vec![1], 0);
    let rename = |old: &str, new: &str| Change::Rename(old.into(), new.into());
    let denied = Err(Error::Denied);
    for path in ["home", "home/a", "home/b", "home/b/open"] {
        run(&mut fs, &folder(path)).unwrap();
    }
    run(&mut fs, &write("system")).unwrap();
    fs.set_rights(&name("system"), None, Some(fs::AS_OWNER | 0o755)).unwrap();
    fs.set_rights(&name("home/a"), Some(1), Some(0o700)).unwrap();
    fs.set_rights(&name("home/b"), Some(2), Some(0o700)).unwrap();
    fs.set_rights(&name("home/b/open"), Some(2), Some(0o777)).unwrap();
    fs.user = 2;
    run(&mut fs, &write("home/b/secret")).unwrap();
    run(&mut fs, &write("home/b/open/x")).unwrap();
    fs.user = 1;
    // Its own folder belongs to it, but nothing else.
    run(&mut fs, &write("home/a/x")).unwrap();
    run(&mut fs, &folder("home/a/c")).unwrap();
    let (own, other) = (name("home/a/x"), name("home/b/secret"));
    for change in [
        write("new"), folder("new"), write("system"), write("home/b/secret"), write("home/b/open/x"), folder("home/b/c"),
        Change::Remove("system".into()), Change::Remove("home/b/open/x".into()), Change::SetTime("system".into(), 1),
        Change::RemoveFolder("home/b".into(), true), Change::RemoveFolder("home/a".into(), true),
        rename("home/a/x", "home/b/open"), rename("home/b/open/x", "home/a"), rename("system", "home/a"), rename("home/a", "home/c"),
    ] {
        assert_eq!(run(&mut fs, &change), denied, "{change:?}");
    }
    assert!(fs.open(&other, fs::READ).is_err_and(|error| error == Error::Denied));
    assert!(fs.open(&name("system"), fs::READ | fs::ENTER).is_ok());
    assert!(fs.open(&own, fs::ENTER).is_err());
    assert_eq!(fs.list(&name("home/b"), |_, _, _| ()), denied);
    assert_eq!(fs.set_rights(&name("system"), None, Some(0o777)), denied);
    assert_eq!(fs.set_rights(&own, Some(0), Some(fs::AS_OWNER | 0o755)), denied);
    let mut names = vec![];
    fs.list(&Name::ROOT, |path, _, _| names.push(String::from_utf8(path.to_vec()).unwrap())).unwrap();
    names.sort();
    assert_eq!(names, ["home/", "home/a/", "home/a/c/", "home/a/x", "home/b/", "system"]);
    // A program loses its owner's rights when somebody else changes it.
    fs.user = 0;
    fs.set_rights(&name("system"), None, Some(fs::AS_OWNER | 0o777)).unwrap();
    fs.user = 1;
    run(&mut fs, &write("system")).unwrap();
    assert_eq!(fs.rights(&name("system")).unwrap().mode, 0o777);
    run(&mut fs, &Change::RemoveFolder("home/a/c".into(), true)).unwrap();
}

fn main() {
    test_pieces();
    test_rights();
    let blocks = Rc::new(RefCell::new(vec![[0; BLOCK_SIZE]; BLOCKS]));
    let mut fs = Fs::format(Ram::new(&blocks, usize::MAX, 0)).unwrap();
    let mut state = State::new();
    let mut seed = 1u64;
    let mut random = |limit: usize| {
        // xorshift
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 20) as usize % limit
    };
    let (mut worked, mut full, mut crashes) = (0, 0, 0);
    for round in 0..20_000 {
        let mut path = || {
            let depth = random(3);
            let parts: Vec<_> = (0..=depth).map(|_| ["a", "b", "c", "dd", "e", "f"][random(6)].to_string()).collect();
            parts.join("/")
        };
        let (path, other) = (path(), path());
        let change = match random(12) {
            // Few files at first, then so many that the directory grows.
            0..=5 => {
                let path = if round % 1000 > 500 { format!("{path}{}", random(9)) } else { path };
                let size = [random(100), random(30_000), random(BLOCKS * BLOCK_SIZE / 3)][random(3)];
                Change::Write(path, (0..size).map(|_| random(256) as u8).collect(), round)
            }
            6..=7 => Change::MakeFolder(path, round),
            8 => Change::Remove(path),
            9 => Change::RemoveFolder(path, random(2) == 0),
            10 => Change::Rename(path, other),
            _ => Change::SetTime(path, round),
        };
        let before = blocks.borrow().clone();
        let result = run(&mut fs, &change);
        full += (result == Err(Error::Full)) as usize;
        let after = if result.is_ok() { expect(&state, &change) } else { state.clone() };
        assert!(read(&mut fs) == after, "{round}: wrong state");
        let end = blocks.borrow().clone();
        // The same again, with a crash at each write.
        for writes in 0.. {
            *blocks.borrow_mut() = before.clone();
            let mut broken = Fs::mount(Ram::new(&blocks, writes, random(8))).unwrap();
            if run(&mut broken, &change) != Err(Error::Disk) {
                break;
            }
            crashes += 1;
            let mut fs = Fs::mount(Ram::new(&blocks, usize::MAX, 0)).expect("no file system after a crash");
            let found = read(&mut fs);
            assert!(found == state || found == after, "{round}: half a change after a crash");
        }
        *blocks.borrow_mut() = end;
        worked += result.is_ok() as usize;
        state = after;
    }
    assert!(worked > 1000 && full > 100, "too little was tested: {worked} {full}");
    println!("file system: {worked} changes, {full} times full, {crashes} crashes");
}
