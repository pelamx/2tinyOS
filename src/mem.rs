//! Physical page allocator and the kernel's page table.

use core::arch::asm;
use core::ptr;
use core::sync::atomic::{AtomicPtr, AtomicUsize, Ordering::Relaxed};

pub const PAGE_SIZE: usize = 4096;
/// The size of a big page, which is one entry in a middle table.
const BIG_PAGE_SIZE: usize = 512 * PAGE_SIZE;

// Programs own the upper half of the 256 GiB that the page tables can address below the gap.
const USER_START: usize = 1 << 37;
/// From here up, memory appears when a program first touches it. The stack grows down from the end.
pub const MEMORY_START: usize = USER_START + USER_START / 2;
pub const USER_END: usize = 2 * USER_START;
const USER_ENTRIES: core::ops::Range<usize> = 128..256;

// QEMU virt's eight virtio devices, one page each. They are mapped just below the programs, out of
// the way of any amount of RAM.
const DEVICES_PHYS: usize = 0x1000_1000;
const DEVICES_START: usize = USER_START - BIG_PAGE_SIZE;

// The "goldfish" clock of QEMU virt, mapped after the virtio devices.
const CLOCK_PHYS: usize = 0x10_1000;
const CLOCK: usize = DEVICES_START + 8 * PAGE_SIZE;

/// The date and time in seconds since 1970.
pub fn clock() -> usize {
    let registers = CLOCK as *const u32;
    // SAFETY: init mapped the clock. Reading the low half first keeps the high half that belongs to it.
    let (low, high) = unsafe { (registers.read_volatile(), registers.add(1).read_volatile()) };
    ((high as usize) << 32 | low as usize) / 1_000_000_000
}

/// Where the virtio devices' registers are mapped.
pub fn device_pages() -> impl Iterator<Item = usize> {
    (0..8).map(|i| DEVICES_START + i * PAGE_SIZE)
}

#[repr(C, align(4096))]
pub struct Page([u64; 512]);

/// Pages that were used and freed form a linked list: each one's first word points to the next.
// shortcut: no lock, because kernel code holds the one in trap.rs
static FREE: AtomicPtr<Page> = AtomicPtr::new(ptr::null_mut());
/// Everything from here to the end of RAM has never been used.
static UNUSED: AtomicUsize = AtomicUsize::new(0);
static FREE_PAGES: AtomicUsize = AtomicUsize::new(0);

/// Returns a zeroed page, or None when memory is full.
pub fn alloc() -> Option<&'static mut Page> {
    let count = FREE_PAGES.load(Relaxed).checked_sub(1)?;
    FREE_PAGES.store(count, Relaxed);
    let mut page = FREE.load(Relaxed);
    // SAFETY: free pages are valid RAM that nobody else references.
    unsafe {
        if page.is_null() {
            page = UNUSED.fetch_add(PAGE_SIZE, Relaxed) as *mut Page;
        } else {
            FREE.store((*page).0[0] as *mut Page, Relaxed);
        }
        (*page).0.fill(0);
        Some(&mut *page)
    }
}

/// Returns pages in a row for the trap stack of a core, or None when memory is full.
pub fn alloc_stack() -> Option<[&'static mut Page; 2]> {
    let count = FREE_PAGES.load(Relaxed).checked_sub(2)?;
    FREE_PAGES.store(count, Relaxed);
    let start = UNUSED.fetch_add(2 * PAGE_SIZE, Relaxed) as *mut Page;
    // SAFETY: init calls this before anything else was freed, so the free pages are the unused ones.
    unsafe { Some([&mut *start, &mut *start.add(1)]) }
}

pub fn free(page: &'static mut Page) {
    page.0[0] = FREE.load(Relaxed) as u64;
    FREE.store(page, Relaxed);
    FREE_PAGES.fetch_add(1, Relaxed);
}

pub fn free_kb() -> usize {
    FREE_PAGES.load(Relaxed) * (PAGE_SIZE / 1024)
}

// Page table entry flags. A and D are preset because some CPUs fault instead of setting them.
const V: u64 = 1 << 0;
const R: u64 = 1 << 1;
pub const W: u64 = 1 << 2;
pub const X: u64 = 1 << 3;
const U: u64 = 1 << 4;
const A: u64 = 1 << 6;
const D: u64 = 1 << 7;

/// satp value of the kernel's own table; 0 (no translation) until init has built it.
static KERNEL_SATP: AtomicUsize = AtomicUsize::new(0);

fn satp(root: &mut Page) -> usize {
    8 << 60 | ptr::from_mut(root).addr() >> 12 // mode 8 = Sv39
}

/// The page that a table entry points to.
fn target(entry: u64) -> *mut Page {
    (entry >> 10 << 12) as *mut Page
}

/// Maps a page (level 0) or a big page (level 1) in a three-level Sv39 table. None means full memory
/// or an address already in use.
fn map(root: &mut Page, virt: usize, phys: usize, flags: u64, level: usize) -> Option<()> {
    let mut table = root;
    for level in (level + 1..3).rev() {
        let entry = &mut table.0[virt >> (12 + 9 * level) & 511];
        if *entry == 0 {
            let next = alloc()?;
            *entry = (ptr::from_mut(next) as u64) >> 12 << 10 | V;
        }
        // SAFETY: entries at these levels only ever point to tables allocated above.
        table = unsafe { &mut *target(*entry) };
    }
    let entry = &mut table.0[virt >> (12 + 9 * level) & 511];
    if *entry != 0 {
        return None;
    }
    *entry = (phys as u64) >> 12 << 10 | flags | A | D | V;
    Some(())
}

/// A user program's memory. The kernel is mapped too, but only the kernel can use that part.
pub struct AddressSpace {
    root: &'static mut Page,
}

impl AddressSpace {
    /// Starts with only the program's arguments, at the very end.
    pub fn new(args: &[u8]) -> Option<AddressSpace> {
        let root = alloc()?;
        let kernel_root = (KERNEL_SATP.load(Relaxed) << 12) as *const Page;
        // SAFETY: init built this table and nothing changes it afterwards. The shift drops the mode bits.
        root.0 = unsafe { (*kernel_root).0 };
        let mut space = AddressSpace { root };
        space.write(USER_END - args.len(), args)?;
        Some(space)
    }

    /// Adds a readable, zeroed page and returns its bytes. None means full
    /// memory, or an address in use or outside the program's part.
    pub fn add_page(&mut self, virt: usize, flags: u64) -> Option<&mut [u8; PAGE_SIZE]> {
        if !(USER_START..USER_END).contains(&virt) {
            return None;
        }
        let page = ptr::from_mut(alloc()?);
        let mapped = map(self.root, virt, page.addr(), U | R | flags, 0);
        // SAFETY: the page was just allocated, and only this address space refers to it.
        unsafe {
            if mapped.is_none() {
                free(&mut *page);
                return None;
            }
            Some(&mut *page.cast())
        }
    }

    /// Reads a byte the program itself could read; None if it could not.
    pub fn read_byte(&mut self, virt: usize) -> Option<u8> {
        // SAFETY: find only returns bytes of pages this address space owns.
        Some(unsafe { self.find(virt, R)?.read() })
    }

    /// Writes where the program itself could write; None if it could not.
    pub fn write(&mut self, start: usize, data: &[u8]) -> Option<()> {
        for (i, &byte) in data.iter().enumerate() {
            // SAFETY: as in read_byte.
            unsafe { self.find(start.checked_add(i)?, W)?.write(byte) };
        }
        Some(())
    }

    /// Finds the physical byte behind a user address, if the program has this permission for it.
    /// Adds a page if the address is in the part where memory appears by itself.
    pub fn find(&mut self, virt: usize, permission: u64) -> Option<*mut u8> {
        if !(USER_START..USER_END).contains(&virt) {
            return None;
        }
        let mut table = ptr::from_mut(self.root);
        for level in [2, 1, 0] {
            // SAFETY: nonzero entries point to pages this address space owns.
            let entry = unsafe { (*table).0[virt >> (12 + 9 * level) & 511] };
            if entry == 0 && virt >= MEMORY_START {
                table = ptr::from_mut(self.add_page(virt & !(PAGE_SIZE - 1), W)?).cast();
                break;
            }
            if entry == 0 || level == 0 && entry & permission == 0 {
                return None;
            }
            table = target(entry);
        }
        Some(table.cast::<u8>().wrapping_add(virt % PAGE_SIZE))
    }
}

/// Must not run while the space is active; switch with activate() first.
impl Drop for AddressSpace {
    fn drop(&mut self) {
        fn free_tree(entry: u64, level: usize) {
            if entry == 0 {
                return;
            }
            // SAFETY: the dropped space owned this page, and nothing else refers to it.
            let page = unsafe { &mut *target(entry) };
            if level > 0 {
                for &child in &page.0 {
                    free_tree(child, level - 1);
                }
            }
            free(page);
        }
        for &entry in &self.root.0[USER_ENTRIES] {
            free_tree(entry, 2);
        }
        // SAFETY: the root goes last and is not used again.
        free(unsafe { &mut *ptr::from_mut(self.root) });
    }
}

/// Switches this core to a program's memory (and sees code that another core just loaded there), or to the kernel's own table for None.
pub fn activate(space: Option<&mut AddressSpace>) {
    let satp = space.map_or(KERNEL_SATP.load(Relaxed), |space| satp(space.root));
    // SAFETY: every table maps all kernel code, data and stacks at the same addresses.
    unsafe { asm!("sfence.vma", "csrw satp, {}", "sfence.vma", "fence.i", in(reg) satp) };
}

// Addresses defined in linker.ld.
unsafe extern "C" {
    static __text_start: u8;
    static __rodata_start: u8;
    static __data_start: u8;
    static __stack_guard: u8;
    static __stack_bottom: u8;
    static __kernel_end: u8;
}

pub fn is_stack_guard(addr: usize) -> bool {
    ((&raw const __stack_guard).addr()..(&raw const __stack_bottom).addr()).contains(&addr)
}

/// Finds the end of RAM by writing to the end of one big page after another, until the CPU objects or
/// the value does not stay.
// shortcut: works on QEMU; read the device tree on boards where other things follow the RAM
fn ram_end() -> usize {
    let end: usize;
    // SAFETY: only changes memory that nothing uses yet. init sets the final trap handler later.
    unsafe {
        asm!(
            "la {tmp}, 2f",
            "csrw stvec, {tmp}",
            "1: add {end}, {end}, {step}",
            "sd {end}, -8({end})",
            "ld {tmp}, -8({end})",
            "beq {tmp}, {end}, 1b",
            ".balign 4",
            "2:",
            tmp = out(reg) _,
            end = inout(reg) (&raw const __text_start).addr() / BIG_PAGE_SIZE * BIG_PAGE_SIZE => end,
            step = in(reg) BIG_PAGE_SIZE,
        );
    }
    end - BIG_PAGE_SIZE
}

pub fn init() {
    let kernel_end = (&raw const __kernel_end).addr();
    // The device pages and the programs need the addresses above.
    let ram_end = ram_end().min(DEVICES_START);
    UNUSED.store(kernel_end, Relaxed);
    FREE_PAGES.store((ram_end - kernel_end) / PAGE_SIZE, Relaxed);

    let root = alloc().unwrap();
    // Virtual addresses equal physical ones. The stack guard page and everything else stay unmapped.
    let rodata = (&raw const __rodata_start).addr();
    let data = (&raw const __data_start).addr();
    let mut addr = (&raw const __text_start).addr();
    while addr < ram_end {
        // The kernel itself needs small pages, which differ in what is allowed.
        if addr % BIG_PAGE_SIZE == 0 {
            map(root, addr, addr, R | W, 1).unwrap();
            addr += BIG_PAGE_SIZE;
            continue;
        }
        let flags = if addr < rodata {
            R | X
        } else if addr < data {
            R
        } else {
            R | W
        };
        if !is_stack_guard(addr) {
            map(root, addr, addr, flags, 0).unwrap();
        }
        addr += PAGE_SIZE;
    }

    for (i, virt) in device_pages().enumerate() {
        map(root, virt, DEVICES_PHYS + i * PAGE_SIZE, R | W, 0).unwrap();
    }
    map(root, CLOCK, CLOCK_PHYS, R, 0).unwrap();

    KERNEL_SATP.store(satp(root), Relaxed);
    activate(None);

    #[cfg(feature = "selftest")]
    self_check();
}

#[cfg(feature = "selftest")]
fn self_check() {
    let before = free_kb();
    let (a, b) = (alloc().unwrap(), alloc().unwrap());
    a.0.fill(u64::MAX);
    assert!(b.0.iter().all(|&word| word == 0));
    let a_addr = ptr::from_mut(a).addr();
    free(b);
    free(a);
    let again = alloc().unwrap();
    assert_eq!(ptr::from_mut(again).addr(), a_addr);
    assert!(again.0.iter().all(|&word| word == 0));
    free(again);
    assert_eq!(free_kb(), before);
}
