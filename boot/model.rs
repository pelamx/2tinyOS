// Used by boot/stub.rs and tools/squash.rs, which must do exactly the same arithmetic.
/// First value of every counter and weight, as f32 bits.
const V: u32 = 0x3e68_3000;
/// Learning rate as f32 bits, and also the hash multiplier.
const LR: u32 = 0x3072_48ab;
/// A counter that guessed wrong becomes counter * D + A.
const D: u32 = 0x3f33_c000;
const A: u32 = 0x3d56_f000;
/// One model each: bit n means "looks at the byte n+1 back". Zero must be last.
const MASKS: [u8; 6] = [3, 5, 2, 10, 1, 0];
