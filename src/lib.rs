//! Byte-exact reimplementation of `d2p.exe`, "D2P - The Darkness II Evolution Engine
//! precompressor".
//!
//! * [`lzf`]: the LZF decoder and the stateful encoder that reproduces the game's blocks;
//! * [`container`]: the D2P stream, scan-mode encoder ([`container::encode`]) and decoder
//!   ([`container::decode`]);
//! * [`toc`]: the encoder that takes the block layout from a `.toc` file.
//!
//! See `docs/FORMAT.md` for the format and `docs/RE_NOTES.md` for where each rule comes from.

#![forbid(unsafe_code)]

pub mod container;
pub mod lzf;
#[doc(hidden)]
pub mod synth;
pub mod toc;

pub use container::{decode, encode, DecodeError, Stats, DEFAULT_SUPERBLOCK, MAGIC};
