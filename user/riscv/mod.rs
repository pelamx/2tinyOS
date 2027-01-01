//! Turns RISC-V instructions into text: RV64 with the extensions I, M, A, C and Zicsr.

use crate::sys::alloc::{format, string::String};

pub const REGISTERS: [&str; 32] = [
    "zero", "ra", "sp", "gp", "tp", "t0", "t1", "t2", "s0", "s1", "a0", "a1", "a2", "a3", "a4", "a5", "a6", "a7", "s2",
    "s3", "s4", "s5", "s6", "s7", "s8", "s9", "s10", "s11", "t3", "t4", "t5", "t6",
];

/// An instruction of 32 bits, taken apart. Which of the numbers mean something depends on `code`.
pub struct Parts {
    pub code: u32,
    pub to: usize,
    pub first: usize,
    second: usize,
    kind: usize,
    /// The highest 7 bits.
    high: u32,
    /// The number in instructions like addi, ld and jalr.
    pub number: i64,
}

pub const AUIPC: u32 = 0x17;
pub const LOAD: u32 = 0x03;
pub const STORE: u32 = 0x23;
pub const ADDI: u32 = 0x13;
pub const JUMP: u32 = 0x6f;
pub const JUMP_TO: u32 = 0x67;
pub const BRANCH: u32 = 0x63;

/// The bits from `low` on.
fn bits(word: u32, low: u32, count: u32) -> u32 {
    word >> low & ((1 << count) - 1)
}

/// Reads the lowest bits as a number that may be negative.
fn signed(value: u32, count: u32) -> i64 {
    ((value << (32 - count)) as i32 >> (32 - count)) as i64
}

pub fn parts(word: u32) -> Parts {
    let high = bits(word, 25, 7);
    let code = bits(word, 0, 7);
    Parts {
        code,
        to: bits(word, 7, 5) as usize,
        first: bits(word, 15, 5) as usize,
        second: bits(word, 20, 5) as usize,
        kind: bits(word, 12, 3) as usize,
        high,
        number: if code == STORE { signed(high << 5 | bits(word, 7, 5), 12) } else { signed(word >> 20, 12) },
    }
}

/// The text of a 32-bit instruction at an address; None if it is not known.
pub fn describe(word: u32, at: usize) -> Option<String> {
    let Parts { code, to, first, second, kind, high, number } = parts(word);
    let (d, a, b) = (REGISTERS[to], REGISTERS[first], REGISTERS[second]);
    let target = |distance: i64| at.wrapping_add(distance as usize);
    // The sign bit of the number chooses between two kinds of shift.
    let shift = |names: [&'static str; 2], count: u32| match word >> (20 + count) {
        0 => Some(names[0]),
        other if other == 0x400 >> count => Some(names[1]),
        _ => None,
    };
    let known = |name: &'static str| Some(name).filter(|name| !name.is_empty());
    Some(match code {
        0x37 => format!("lui {d}, {:#x}", word >> 12),
        AUIPC => format!("auipc {d}, {:#x}", word >> 12),
        JUMP => {
            let distance = bits(word, 31, 1) << 20 | bits(word, 12, 8) << 12 | bits(word, 20, 1) << 11 | bits(word, 21, 10) << 1;
            let target = target(signed(distance, 21));
            if to == 0 { format!("j {target:#x}") } else { format!("jal {d}, {target:#x}") }
        }
        JUMP_TO if kind == 0 => match (to, first, number) {
            (0, 1, 0) => "ret".into(),
            (0, _, 0) => format!("jr {a}"),
            _ => format!("jalr {d}, {number}({a})"),
        },
        BRANCH => {
            let name = known(["beq", "bne", "", "", "blt", "bge", "bltu", "bgeu"][kind])?;
            let distance = bits(word, 31, 1) << 12 | bits(word, 7, 1) << 11 | bits(word, 25, 6) << 5 | bits(word, 8, 4) << 1;
            let target = target(signed(distance, 13));
            if second == 0 && kind < 2 { format!("{name}z {a}, {target:#x}") } else { format!("{name} {a}, {b}, {target:#x}") }
        }
        LOAD => format!("{} {d}, {number}({a})", known(["lb", "lh", "lw", "ld", "lbu", "lhu", "lwu", ""][kind])?),
        STORE => format!("{} {b}, {number}({a})", known(["sb", "sh", "sw", "sd", "", "", "", ""][kind])?),
        ADDI => match (kind, to, first, number) {
            (0, 0, 0, 0) => "nop".into(),
            (0, _, 0, _) => format!("li {d}, {number}"),
            (0, _, _, 0) => format!("mv {d}, {a}"),
            (1, ..) => format!("{} {d}, {a}, {}", shift(["slli", ""], 6).and_then(known)?, bits(word, 20, 6)),
            (5, ..) => format!("{} {d}, {a}, {}", shift(["srli", "srai"], 6)?, bits(word, 20, 6)),
            _ => format!("{} {d}, {a}, {number}", ["addi", "", "slti", "sltiu", "xori", "", "ori", "andi"][kind]),
        },
        0x1b => match kind {
            0 => format!("addiw {d}, {a}, {number}"),
            1 => format!("{} {d}, {a}, {second}", shift(["slliw", ""], 5).and_then(known)?),
            5 => format!("{} {d}, {a}, {second}", shift(["srliw", "sraiw"], 5)?),
            _ => return None,
        },
        0x33 if high == 0 && kind == 0 && first == 0 => format!("mv {d}, {b}"),
        0x33 | 0x3b => {
            let name = match high {
                0 => ["add", "sll", "slt", "sltu", "xor", "srl", "or", "and"][kind],
                1 => ["mul", "mulh", "mulhsu", "mulhu", "div", "divu", "rem", "remu"][kind],
                0x20 => ["sub", "", "", "", "", "sra", "", ""][kind],
                _ => "",
            };
            // Those with a w at the end use only the lower 32 bits; not all exist.
            let is_short = code == 0x3b;
            if is_short && !matches!((high, kind), (0 | 0x20, 0 | 5) | (0, 1) | (1, 0 | 4..)) {
                return None;
            }
            format!("{}{} {d}, {a}, {b}", known(name)?, if is_short { "w" } else { "" })
        }
        0x2f => {
            let size = known(["", "", "w", "d", "", "", "", ""][kind])?;
            let order = ["", ".rl", ".aq", ".aqrl"][bits(word, 25, 2) as usize];
            let name = match bits(word, 27, 5) {
                2 if second == 0 => return Some(format!("lr.{size}{order} {d}, ({a})")),
                3 => "sc",
                0 => "amoadd",
                1 => "amoswap",
                4 => "amoxor",
                8 => "amoor",
                12 => "amoand",
                16 => "amomin",
                20 => "amomax",
                24 => "amominu",
                28 => "amomaxu",
                _ => return None,
            };
            format!("{name}.{size}{order} {d}, {b}, ({a})")
        }
        0x0f if word == 0x100f => "fence.i".into(),
        0x0f if kind == 0 && to == 0 && first == 0 && word >> 28 == 0 => {
            let set = |value: u32| -> String {
                if value == 0 {
                    return "0".into();
                }
                "iorw".chars().zip([8, 4, 2, 1]).filter(|(_, bit)| value & bit != 0).map(|(c, _)| c).collect()
            };
            format!("fence {}, {}", set(bits(word, 24, 4)), set(bits(word, 20, 4)))
        }
        0x73 => match (word, kind) {
            (0x73, _) => "ecall".into(),
            (0x10_0073, _) => "ebreak".into(),
            (_, 0 | 4) => return None,
            _ => {
                let register = match word >> 20 {
                    0xc00 => "cycle".into(),
                    0xc01 => "time".into(),
                    0xc02 => "instret".into(),
                    other => format!("{other:#x}"),
                };
                let name = ["", "csrrw", "csrrs", "csrrc", "", "csrrwi", "csrrsi", "csrrci"][kind];
                if kind > 4 { format!("{name} {d}, {register}, {first}") } else { format!("{name} {d}, {register}, {a}") }
            }
        },
        _ => return None,
    })
}

/// The 32-bit instruction that a 16-bit one stands for; None if it is not known.
pub fn expand(half: u16) -> Option<u32> {
    let half = half as u32;
    let at = |low, count| bits(half, low, count);
    // Three bits choose one of the registers s0 to a5.
    let (to, second) = (at(7, 5), at(2, 5));
    let (short_first, short_second) = (at(7, 3) + 8, at(2, 3) + 8);
    let small = signed(at(12, 1) << 5 | second, 6) as u32;
    let shift = at(12, 1) << 5 | second;
    let with_number = |code: u32, kind: u32, to: u32, first: u32, number: u32| number << 20 | first << 15 | kind << 12 | to << 7 | code;
    let with_two = |code: u32, kind: u32, high: u32, to: u32, first: u32, second: u32| {
        high << 25 | second << 20 | first << 15 | kind << 12 | to << 7 | code
    };
    let store = |kind, first, second, number: u32| with_two(STORE, kind, number >> 5, number & 31, first, second);
    let word_offset = at(10, 3) << 3 | at(6, 1) << 2 | at(5, 1) << 6;
    let double_offset = at(10, 3) << 3 | at(5, 2) << 6;
    let jump = || {
        let distance = at(12, 1) << 11 | at(8, 1) << 10 | at(9, 2) << 8 | at(6, 1) << 7 | at(7, 1) << 6 | at(2, 1) << 5
            | at(11, 1) << 4 | at(3, 3) << 1;
        let distance = signed(distance, 12) as u32;
        bits(distance, 20, 1) << 31 | bits(distance, 1, 10) << 21 | bits(distance, 11, 1) << 20 | bits(distance, 12, 8) << 12 | JUMP
    };
    let branch = |kind| {
        let distance = at(12, 1) << 8 | at(5, 2) << 6 | at(2, 1) << 5 | at(10, 2) << 3 | at(3, 2) << 1;
        let distance = signed(distance, 9) as u32;
        let (high, low) = (bits(distance, 12, 1) << 6 | bits(distance, 5, 6), bits(distance, 1, 4) << 1 | bits(distance, 11, 1));
        with_two(BRANCH, kind, high, low, short_first, 0)
    };
    Some(match (at(0, 2), at(13, 3)) {
        (0, 0) => {
            let number = at(7, 4) << 6 | at(11, 2) << 4 | at(5, 1) << 3 | at(6, 1) << 2;
            (number != 0).then_some(with_number(ADDI, 0, short_second, 2, number))?
        }
        (0, 2) => with_number(LOAD, 2, short_second, short_first, word_offset),
        (0, 3) => with_number(LOAD, 3, short_second, short_first, double_offset),
        (0, 6) => store(2, short_first, short_second, word_offset),
        (0, 7) => store(3, short_first, short_second, double_offset),
        (1, 0) => with_number(ADDI, 0, to, to, small),
        (1, 1) if to != 0 => with_number(0x1b, 0, to, to, small),
        (1, 2) => with_number(ADDI, 0, to, 0, small),
        (1, 3) if small == 0 => return None,
        (1, 3) if to == 2 => {
            let number = at(12, 1) << 9 | at(3, 2) << 7 | at(5, 1) << 6 | at(2, 1) << 5 | at(6, 1) << 4;
            with_number(ADDI, 0, 2, 2, signed(number, 10) as u32)
        }
        (1, 3) => small << 12 | to << 7 | 0x37,
        (1, 4) => match (at(10, 2), at(12, 1), at(5, 2)) {
            (0, ..) => with_number(ADDI, 5, short_first, short_first, shift),
            (1, ..) => with_number(ADDI, 5, short_first, short_first, 0x400 | shift),
            (2, ..) => with_number(ADDI, 7, short_first, short_first, small),
            (_, 0, kind) => {
                let high = if kind == 0 { 0x20 } else { 0 };
                with_two(0x33, [0, 4, 6, 7][kind as usize], high, short_first, short_first, short_second)
            }
            (_, _, kind @ 0..2) => with_two(0x3b, 0, [0x20, 0][kind as usize], short_first, short_first, short_second),
            _ => return None,
        },
        (1, 5) => jump(),
        (1, 6) => branch(0),
        (1, 7) => branch(1),
        (2, 0) => with_number(ADDI, 1, to, to, shift),
        (2, 2) if to != 0 => with_number(LOAD, 2, to, 2, at(12, 1) << 5 | at(4, 3) << 2 | at(2, 2) << 6),
        (2, 3) if to != 0 => with_number(LOAD, 3, to, 2, at(12, 1) << 5 | at(5, 2) << 3 | at(2, 3) << 6),
        (2, 4) => match (at(12, 1), to, second) {
            (0, 0, 0) => return None,
            (1, 0, 0) => 0x10_0073,
            (link, _, 0) => with_number(JUMP_TO, 0, link, to, 0),
            (0, ..) => with_two(0x33, 0, 0, to, 0, second),
            _ => with_two(0x33, 0, 0, to, to, second),
        },
        (2, 6) => store(2, 2, second, at(9, 4) << 2 | at(7, 2) << 6),
        (2, 7) => store(3, 2, second, at(10, 3) << 3 | at(7, 3) << 6),
        _ => return None,
    })
}
