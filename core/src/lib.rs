//! C64-TAP-2-PRG core.
//!
//! 1. `tap`     reads the TAP file and decodes normal KERNAL blocks
//! 2. `machine` a small C64 (6510, CIAs, datasette) that runs the original
//!              loader from the tape, `rom` replaces the ROM routines
//! 3. `freeze`  turns the finished memory into one self-starting PRG
//! 4. `turbo`   finds saved Turbo Tape 64 files without a loader

pub mod analyze;
pub mod cheat;
pub mod basic;
pub mod cpu;
pub mod freeze;
pub mod levels;
pub mod machine;
pub mod media;

pub mod rom;
pub mod tap;
pub mod tiny;
pub mod turbo;
pub mod vic;

pub use analyze::{analyze, Output, Program, Status, TapeInfo};
pub use c64pack_core::{pack::Effect, Mode};
pub use freeze::{Menu, Options};
