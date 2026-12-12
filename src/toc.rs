//! `d2p e -toc X.toc`: take the block layout from the package's table of contents instead of
//! scanning for it.
//!
//! The `.toc` file starts with the magic `u32le 0x1867C64E` and a second `u32`, then holds
//! 0x60-byte entries from offset 8. d2p.exe reads, from each entry, `u64le offset` at +0x00,
//! `u32le csize` at +0x10 and `u32le usize` at +0x14 (the name is at +0x20). Entries whose
//! offset is `u64::MAX` (directories) or whose `csize` is 0 are skipped; an entry is "stored"
//! when `csize == usize`.

use crate::container::{header, Stats, Writer};
use std::fmt;

/// Magic of a `.toc` file, little-endian `u32` at offset 0.
pub const TOC_MAGIC: u32 = 0x1867_c64e;
const ENTRY: usize = 0x60;

/// One entry of the toc, as d2p.exe keeps it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Entry {
    pub offset: u64,
    pub len: u64,
    pub stored: bool,
}

/// The toc file is not one ("d2p: '%s' is not a .toc file").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotAToc;

impl fmt::Display for NotAToc {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("not a .toc file")
    }
}

impl std::error::Error for NotAToc {}

/// The layout d2p.exe derives from a toc: entries sorted by offset (longer first at equal
/// offsets), overlaps resolved. Returns the entries and the number of overlapped ones.
pub fn parse(toc: &[u8]) -> Result<(Vec<Entry>, u64), NotAToc> {
    if toc.len() < 8 || u32::from_le_bytes([toc[0], toc[1], toc[2], toc[3]]) != TOC_MAGIC {
        return Err(NotAToc);
    }
    let mut v = Vec::new();
    let mut p = 8;
    while p + ENTRY <= toc.len() {
        let e = &toc[p..p + ENTRY];
        let off = u64::from_le_bytes(e[0..8].try_into().unwrap());
        let cs = u32::from_le_bytes(e[0x10..0x14].try_into().unwrap());
        let us = u32::from_le_bytes(e[0x14..0x18].try_into().unwrap());
        if off != u64::MAX && cs != 0 {
            v.push(Entry {
                offset: off,
                len: u64::from(cs),
                stored: cs == us,
            });
        }
        p += ENTRY;
    }
    // std::sort with "offset ascending, then length descending". It is not stable; entries
    // equal in both keys can only differ in `stored`, and the second of them is dropped below
    // as contained in the first, so a stable sort gives the same layout except in that case.
    v.sort_by(|a, b| a.offset.cmp(&b.offset).then(b.len.cmp(&a.len)));
    let mut out = Vec::with_capacity(v.len());
    let mut end = 0u64;
    let mut overlapped = 0u64;
    for mut e in v {
        if end < e.offset.wrapping_add(e.len) {
            if e.offset < end {
                overlapped += 1;
                e.len = e.len.wrapping_add(e.offset.wrapping_sub(end));
                e.offset = end;
                e.stored = true;
            }
            out.push(e);
            end = e.offset.wrapping_add(e.len);
        } else {
            overlapped += 1;
        }
    }
    Ok((out, overlapped))
}

/// Statistics of the toc pass, beyond [`Stats`].
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct TocStats {
    pub entries: u64,
    pub stored: u64,
    pub stored_bytes: u64,
    pub block_runs: u64,
    pub overlapped: u64,
    pub outside_bytes: u64,
    pub bad_entries: u64,
    pub bad_bytes: u64,
    pub input_short: bool,
}

/// `d2p e -toc`: encode `input` (one `.cache`) with the layout of `toc`.
///
/// Gaps between entries, stored entries and everything after the last entry are copied as
/// they are. A compressed entry is read as a run of blocks; at the first header or payload
/// that does not check out, the rest of the entry is copied as it is.
pub fn encode(
    input: &[u8],
    toc: &[u8],
    superblock: usize,
    out: &mut Vec<u8>,
) -> Result<(Stats, TocStats), NotAToc> {
    let (entries, overlapped) = parse(toc)?;
    let mut ts = TocStats {
        entries: entries.len() as u64,
        overlapped,
        ..TocStats::default()
    };
    let mut w = Writer::new(out, superblock);
    let n = input.len() as u64;
    let mut pos = 0u64;
    let mut short = false;
    // copy up to `len` bytes from `pos`, as many as the input has
    let copy = |w: &mut Writer, pos: &mut u64, len: u64| -> u64 {
        let k = len.min(n - *pos);
        w.raw(&input[*pos as usize..(*pos + k) as usize]);
        *pos += k;
        k
    };
    for e in &entries {
        if pos < e.offset {
            let gap = e.offset - pos;
            let k = copy(&mut w, &mut pos, gap);
            ts.outside_bytes += k;
            if k < gap {
                break;
            }
        }
        if e.stored {
            ts.stored += 1;
            let k = copy(&mut w, &mut pos, e.len);
            ts.stored_bytes += k;
            if k < e.len {
                short = true;
                break;
            }
            continue;
        }
        ts.block_runs += 1;
        let end = e.offset.wrapping_add(e.len);
        let mut ok = true;
        while pos < end {
            let rem = end - pos;
            let avail = n - pos;
            if rem < 4 || avail < 4 {
                ok = false;
                break;
            }
            let (cl, dl) = header(&input[pos as usize..]);
            let need = cl as u64 + 4;
            if cl == 0 || dl == 0 || dl < cl || rem < need || avail < need {
                ok = false;
                break;
            }
            let s = (pos + 4) as usize;
            if !w.block(&input[s..s + cl], dl) {
                ok = false;
                break;
            }
            pos += need;
        }
        if !ok {
            let rem = end - pos;
            ts.bad_entries += 1;
            let k = copy(&mut w, &mut pos, rem);
            ts.bad_bytes += k;
            if k < rem {
                short = true;
                break;
            }
        }
    }
    if !short {
        let rest = n - pos;
        ts.outside_bytes += rest;
        copy(&mut w, &mut pos, rest);
    }
    ts.input_short = short;
    Ok((w.finish(), ts))
}
