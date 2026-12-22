//! C64-Packer core: compression formats, 6502 decrunchers (ACME source),
//! a small 6502 assembler, a 6502 emulator for verification and the
//! PRG / data packing front ends.

pub mod asm;
pub mod cpu;
pub mod decrunch;
pub mod fast;
pub mod matchfind;
pub mod pack;
pub mod stark;

/// Packing mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Best ratio (bit oriented, Elias gamma codes).
    Strong,
    /// Byte oriented, faster to decrunch.
    Fast,
}

impl Mode {
    pub fn compress(self, data: &[u8]) -> Vec<u8> {
        match self {
            Mode::Strong => stark::compress(data),
            Mode::Fast => fast::compress(data),
        }
    }

    /// Decompress and return (data, max_overlap) where max_overlap is the
    /// largest value of (bytes written - packed bytes consumed) seen after
    /// any match. It is needed for safe in-place decrunching.
    pub fn decompress(self, packed: &[u8]) -> Result<(Vec<u8>, i64), String> {
        match self {
            Mode::Strong => stark::decompress(packed),
            Mode::Fast => fast::decompress(packed),
        }
    }
}
