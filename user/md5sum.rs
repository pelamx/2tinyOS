//! Prints or checks MD5 checksums: md5sum FILE..., md5sum -c LIST. Good against accidents, not against attackers.
#![no_std]
#![no_main]

mod sys;

use sys::Options;
use sys::alloc::string::String;
use sys::alloc::vec::Vec;

const SHIFTS: [[u32; 4]; 4] = [[7, 12, 17, 22], [5, 9, 14, 20], [4, 11, 16, 23], [6, 10, 15, 21]];

#[rustfmt::skip]
const K: [u32; 64] = [
    0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613, 0xfd469501,
    0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193, 0xa679438e, 0x49b40821,
    0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d, 0x02441453, 0xd8a1e681, 0xe7d3fbc8,
    0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed, 0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a,
    0xfffa3942, 0x8771f681, 0x6d9d6122, 0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70,
    0x289b7ec6, 0xeaa127fa, 0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665,
    0xf4292244, 0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
    0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb, 0xeb86d391,
];

fn main(args: &str) {
    let options = Options::new(args, "<c", 1, "md5sum [-c listedekileri denetler] <ad>...");
    for (name, data) in options.files() {
        if !options.has('c') {
            println!("{}  {name}", checksum(data));
            continue;
        }
        for line in str::from_utf8(data).unwrap_or("").lines() {
            let Some((wanted, name)) = line.split_once(' ') else {
                eprintln!("satır anlaşılmadı: {line}");
                continue;
            };
            let name = name.trim_start_matches([' ', '*']);
            if let Some(data) = sys::try_load(name) {
                println!("{name}: {}", if checksum(data) == wanted.to_ascii_lowercase() { "TAMAM" } else { "HATALI" });
            }
        }
    }
}

fn checksum(data: &[u8]) -> String {
    let mut state = [0x67452301u32, 0xefcdab89, 0x98badcfe, 0x10325476];
    let (blocks, rest) = data.as_chunks();
    blocks.iter().for_each(|block| add(&mut state, block));
    // The end: the rest, a 1 bit, zeros and the size in bits.
    let mut end = Vec::from(rest);
    end.push(0x80);
    while end.len() % 64 != 56 {
        end.push(0);
    }
    end.extend((data.len() as u64 * 8).to_le_bytes());
    end.as_chunks().0.iter().for_each(|block| add(&mut state, block));
    state.iter().flat_map(|word| word.to_le_bytes()).map(|byte| sys::alloc::format!("{byte:02x}")).collect()
}

fn add(state: &mut [u32; 4], block: &[u8; 64]) {
    let words: Vec<u32> = block.as_chunks().0.iter().map(|bytes| u32::from_le_bytes(*bytes)).collect();
    let [mut a, mut b, mut c, mut d] = *state;
    for i in 0..64 {
        let (mix, word) = match i / 16 {
            0 => (b & c | !b & d, i),
            1 => (d & b | !d & c, (5 * i + 1) % 16),
            2 => (b ^ c ^ d, (3 * i + 5) % 16),
            _ => (c ^ (b | !d), 7 * i % 16),
        };
        let sum = a.wrapping_add(mix).wrapping_add(K[i]).wrapping_add(words[word]);
        (a, d, c, b) = (d, c, b, b.wrapping_add(sum.rotate_left(SHIFTS[i / 16][i % 4])));
    }
    for (word, new) in state.iter_mut().zip([a, b, c, d]) {
        *word = word.wrapping_add(new);
    }
}
