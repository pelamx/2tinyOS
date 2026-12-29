//! Compresses the kernel for boot/stub.rs: squash KERNEL OUTPUT
use std::{env, fs};
include!("../boot/model.rs");

/// Where the kernel is linked to run (linker.ld).
const BASE: usize = 0x8020_3000;

/// The kernel's bytes as they lie in memory.
fn flat(e: &[u8]) -> Vec<u8> {
    let g = |o: usize, n: usize| (0..n).rev().fold(0, |a, i| a << 8 | e[o + i] as usize);
    let mut out = vec![];
    for i in 0..g(56, 2) {
        let p = g(32, 8) + i * g(54, 2);
        let (offset, addr, size) = (g(p + 8, 8), g(p + 16, 8), g(p + 32, 8));
        if g(p, 4) == 1 && size > 0 {
            out.resize(addr - BASE, 0);
            out.extend(&e[offset..offset + size]);
        }
    }
    out
}

const CELLS: usize = 1 << 18;

struct Model { cells: Vec<[f32; 2]>, weights: Vec<[f32; 8]> }

impl Model {
    /// Codes one byte; coder gets the chance of a zero bit and returns the bit.
    fn byte(&mut self, buf: &[u8], mut coder: impl FnMut(f32) -> usize) -> u8 {
        let mut ctx = 2 | buf.len() & 1;
        while ctx < 512 {
            let mut found = [(0, 0.0); 8];
            let mut x = 0.0;
            for (i, &mask) in MASKS.iter().enumerate() {
                let mut hash = mask as u32;
                for n in (0..8).filter(|n| mask >> n & 1 != 0) {
                    hash = hash.wrapping_add(buf[buf.len() - 1 - n] as u32).wrapping_mul(LR);
                }
                let cell = (hash.wrapping_add(ctx as u32).wrapping_mul(LR) >> 14) as usize;
                let [zeros, ones] = self.cells[cell];
                // The bits of a float are close to its logarithm.
                let stretch = (zeros.to_bits() as i32 - ones.to_bits() as i32) as f32;
                x = self.weights[ctx][i].mul_add(stretch, x);
                found[i] = (cell, stretch);
            }
            let odds = f32::from_bits((x as i32 + 0x3f80_0000) as u32);
            let p = odds / (odds + 1.0);
            let bit = coder(p);
            let error = if bit == 0 { 1.0 - p } else { 1.0 - p - 1.0 };
            for i in 0..MASKS.len() {
                // Read again: two models may share a cell.
                let c = &mut self.cells[found[i].0];
                let stretch = (c[0].to_bits() as i32 - c[1].to_bits() as i32) as f32;
                let w = &mut self.weights[ctx][i];
                *w = (error * f32::from_bits(LR)).mul_add(stretch, *w);
                c[bit] += 1.0;
                c[1 - bit] = c[1 - bit].mul_add(f32::from_bits(D), f32::from_bits(A));
            }
            ctx = ctx * 2 + bit;
        }
        ctx as u8
    }
}

fn model() -> (Model, Vec<u8>) {
    // The stub fills the 32 bytes before the output too, and they count as history.
    let v = f32::from_bits(V);
    (Model { cells: vec![[v; 2]; CELLS], weights: vec![[v; 8]; 512] }, V.to_le_bytes().repeat(8))
}

fn compress(data: &[u8]) -> Vec<u8> {
    let (mut model, mut buf) = model();
    let (mut low, mut range, mut out) = (0usize, 1usize << 24, vec![]);
    let carry = |out: &mut Vec<u8>, low: &mut usize| {
        if *low >> 32 != 0 {
            *low &= 0xffff_ffff;
            for byte in out.iter_mut().rev() { *byte = byte.wrapping_add(1); if *byte != 0 { break } }
        }
    };
    for &byte in data {
        let mut n = 8;
        model.byte(&buf, |p| {
            while range >> 24 == 0 { out.push((low >> 24) as u8); low = low << 8 & 0xffff_ffff; range <<= 8; }
            n -= 1;
            let bit = (byte >> n & 1) as usize;
            let bound = (range as f32 * p) as usize;
            assert!(bound > 0 && bound < range);
            if bit == 0 { range = bound } else { low += bound; range -= bound; carry(&mut out, &mut low); }
            bit
        });
        buf.push(byte);
    }
    // The shortest ending that decodes the same whatever bytes follow it.
    let end = low + range;
    for bytes in 1..=4 {
        let unit = 1usize << (32 - 8 * bytes);
        let mut value = low.next_multiple_of(unit);
        if value + unit <= end {
            carry(&mut out, &mut value);
            out.extend(&(value as u32).to_be_bytes()[..bytes]);
            break;
        }
    }
    assert_eq!(out.remove(0), 0);
    out
}

fn decompress(data: &[u8], len: usize, filler: u8) -> Vec<u8> {
    let (mut model, mut buf) = model();
    let start = buf.len();
    let (mut code, mut range, mut input, mut read) = (0, 1usize, data.iter(), 0);
    while buf.len() < start + len {
        // The stub stops after a byte once it has read this far.
        assert!(read < data.len() + 6);
        let byte = model.byte(&buf, |p| {
            while range >> 24 == 0 { range <<= 8; read += 1; code = code << 8 | *input.next().unwrap_or(&filler) as usize; }
            let bound = (range as f32 * p) as usize;
            if code < bound { range = bound; 0 } else { code -= bound; range -= bound; 1 }
        });
        buf.push(byte);
    }
    buf.split_off(start)
}

fn main() {
    let args: Vec<String> = env::args().collect();
    let kernel = flat(&fs::read(&args[1]).unwrap());
    let data = compress(&kernel);
    for filler in [0, 255] {
        assert!(decompress(&data, kernel.len(), filler) == kernel);
    }
    println!("kernel {} -> {}", kernel.len(), data.len());
    fs::write(&args[2], data).unwrap();
}
