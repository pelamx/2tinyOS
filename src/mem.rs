//! Physical page allocator and the kernel's page table.

use core::arch::asm;
use core::ptr;
use core::sync::atomic::{AtomicPtr, AtomicUsize, Ordering::Relaxed};


pub const PAGE_SIZE: usize = 4096;
// shortcut: matches -m 8M in qemu.sh; read it from the device tree when the size can vary
const RAM_END: usize = 0x8080_0000;

// QEMU virt's eight virtio devices, one page each. They are mapped above RAM,
// because their real addresses fall into the part that belongs to user programs.
const DEVICES_PHYS: usize = 0x1000_1000;
const DEVICES_START: usize = 0x1_4000_0000;

/// Where the virtio devices' registers are mapped.
pub fn device_pages() -> impl Iterator<Item = usize> {
    (0..8).map(|i| DEVICES_START + i * PAGE_SIZE)
}

// User programs own the first GiB of addresses, which is one entry of the root table.
const USER_END: usize = 1 << 30;
pub const USER_STACK_TOP: usize = USER_END;
pub const USER_STACK_BOTTOM: usize = USER_STACK_TOP - 16 * 1024;

#[repr(C, align(4096))]
pub struct Page([u64; 512]);

/// Free pages form a linked list: each one's first word points to the next.
// shortcut: no lock, because kernel code holds the one in trap.rs
static FREE: AtomicPtr<Page> = AtomicPtr::new(ptr::null_mut());

/// Returns a zeroed page, or None when memory is full.
pub fn alloc() -> Option<&'static mut Page> {
    // SAFETY: pages on the free list are valid RAM that nobody else references.
    let page = unsafe { FREE.load(Relaxed).as_mut()? };
    FREE.store(page.0[0] as *mut Page, Relaxed);
    page.0.fill(0);
    Some(page)
}

pub fn free(page: &'static mut Page) {
    page.0[0] = FREE.load(Relaxed) as u64;
    FREE.store(page, Relaxed);
}

pub fn free_kb() -> usize {
    let mut page: *const Page = FREE.load(Relaxed);
    let mut kb = 0;
    while !page.is_null() {
        kb += PAGE_SIZE / 1024;
        // SAFETY: free pages are valid RAM, and their first word is the next one's address.
        page = unsafe { (*page).0[0] as *const Page };
    }
    kb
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

/// Maps one page in a three-level Sv39 table. None means full memory or an address already in use.
fn map(root: &mut Page, virt: usize, phys: usize, flags: u64) -> Option<()> {
    let mut table = root;
    for level in [2, 1] {
        let entry = &mut table.0[virt >> (12 + 9 * level) & 511];
        if *entry == 0 {
            let next = alloc()?;
            *entry = (ptr::from_mut(next) as u64) >> 12 << 10 | V;
        }
        // SAFETY: entries at these levels only ever point to tables allocated above.
        table = unsafe { &mut *target(*entry) };
    }
    let entry = &mut table.0[virt >> 12 & 511];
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
    /// Starts with only a stack, which has the program's arguments at its very top.
    pub fn new(args: &[u8]) -> Option<AddressSpace> {
        let root = alloc()?;
        let kernel_root = (KERNEL_SATP.load(Relaxed) << 12) as *const Page;
        // SAFETY: init built this table and nothing changes it afterwards. The shift drops the mode bits.
        root.0 = unsafe { (*kernel_root).0 };
        let mut space = AddressSpace { root };
        for addr in (USER_STACK_BOTTOM..USER_STACK_TOP).step_by(PAGE_SIZE) {
            space.add_page(addr, W)?;
        }
        space.write(USER_STACK_TOP.checked_sub(args.len())?, args)?;
        Some(space)
    }

    /// Adds a readable, zeroed page and returns its bytes. `virt` must be below USER_END.
    pub fn add_page(&mut self, virt: usize, flags: u64) -> Option<&mut [u8; PAGE_SIZE]> {
        let page = ptr::from_mut(alloc()?);
        let mapped = map(self.root, virt, page.addr(), U | R | flags);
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
    pub fn read_byte(&self, virt: usize) -> Option<u8> {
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
    fn find(&self, virt: usize, permission: u64) -> Option<*mut u8> {
        if virt >= USER_END {
            return None;
        }
        let mut table = ptr::from_ref(&*self.root).cast_mut();
        for level in [2, 1, 0] {
            // SAFETY: nonzero entries point to pages this address space owns.
            let entry = unsafe { (*table).0[virt >> (12 + 9 * level) & 511] };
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
        free_tree(self.root.0[0], 2);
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

pub fn init() {
    let kernel_end = (&raw const __kernel_end).addr();
    for addr in (kernel_end..RAM_END).step_by(PAGE_SIZE) {
        // SAFETY: RAM past the kernel image is unused.
        free(unsafe { &mut *(addr as *mut Page) });
    }

    let root = alloc().unwrap();
    // Virtual addresses equal physical ones. The stack guard page and everything else stay unmapped.
    let rodata = (&raw const __rodata_start).addr();
    let data = (&raw const __data_start).addr();
    for addr in ((&raw const __text_start).addr()..RAM_END).step_by(PAGE_SIZE) {
        let flags = if addr < rodata {
            R | X
        } else if addr < data {
            R
        } else {
            R | W
        };
        if !is_stack_guard(addr) {
            map(root, addr, addr, flags).unwrap();
        }
    }

    for (i, virt) in device_pages().enumerate() {
        map(root, virt, DEVICES_PHYS + i * PAGE_SIZE, R | W).unwrap();
    }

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
