//! The D2P container: what `d2p e` writes and `d2p d` reads.
//!
//! ```text
//! file       = "D2P" 0x03, superblock*, u32le 0
//! superblock = u32le ctl_len (> 0), ctl[ctl_len], data[...]
//! ctl        = op*
//! op 0 n                      copy n bytes of data as they are             ("other bytes")
//! op 1 n                      stored block: header (n, n), then n data bytes (raw, cl == dl)
//! op 2 n                      exact block: compress n data bytes; header (len, n), compressed
//! op 3 n pre suf mid bytes[mid]  patched block: compress n data bytes into C; the original
//!                             compressed stream is C[..pre] ++ bytes ++ C[len(C)-suf..]
//! ```
//! Numbers in `ctl` are LEB128 (7 bits per byte, low first). Block headers in the original are
//! big-endian `u16 cl, u16 dl`. The data part of a superblock is the concatenation of the
//! payloads of its ops; its length is not stored. d2p.exe runs its compressor for ops 1, 2 and
//! 3 in order with one table for the whole run; the table's history cannot change the output
//! (see [`crate::lzf`]), so this port keeps one table too only to mirror the original.

use crate::lzf::{self, Compressor};
use std::fmt;

/// File magic, "D2P" and format version 3.
pub const MAGIC: [u8; 4] = *b"D2P\x03";
/// Default superblock size, d2p.exe `-b 32`.
pub const DEFAULT_SUPERBLOCK: usize = 32 << 20;

/// Statistics `d2p e` prints with its summary line.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Stats {
    pub blocks: u64,
    pub exact: u64,
    pub patched: u64,
    pub raw: u64,
    pub other_bytes: u64,
    pub superblocks: u64,
}

pub(crate) fn put_varint(v: &mut Vec<u8>, mut x: u64) {
    while x > 0x7f {
        v.push((x as u8) | 0x80);
        x >>= 7;
    }
    v.push(x as u8);
}

/// Encoder state shared by the scan and toc modes.
pub(crate) struct Writer<'o> {
    out: &'o mut Vec<u8>,
    ctl: Vec<u8>,
    data: Vec<u8>,
    pending: u64,
    sb: usize,
    pub(crate) lzf: Compressor,
    scratch: Vec<u8>,
    recomp: Vec<u8>,
    pub(crate) stats: Stats,
}

impl<'o> Writer<'o> {
    pub(crate) fn new(out: &'o mut Vec<u8>, superblock: usize) -> Self {
        out.extend_from_slice(&MAGIC);
        Writer {
            out,
            ctl: Vec::new(),
            data: Vec::new(),
            pending: 0,
            sb: superblock.max(1),
            lzf: Compressor::new(),
            scratch: Vec::new(),
            recomp: Vec::new(),
            stats: Stats::default(),
        }
    }

    fn flush_pending(&mut self) {
        if self.pending != 0 {
            self.ctl.push(0);
            put_varint(&mut self.ctl, self.pending);
            self.stats.other_bytes += self.pending;
            self.pending = 0;
        }
    }

    /// Write out the current superblock, if it holds anything.
    pub(crate) fn flush(&mut self) {
        self.flush_pending();
        if !self.ctl.is_empty() {
            self.out
                .extend_from_slice(&(self.ctl.len() as u32).to_le_bytes());
            self.out.extend_from_slice(&self.ctl);
            self.out.extend_from_slice(&self.data);
            self.ctl.clear();
            self.data.clear();
            self.stats.superblocks += 1;
        }
    }

    fn check_full(&mut self) {
        if self.data.len() >= self.sb {
            self.flush();
        }
    }

    /// Copy bytes as they are (op 0). A superblock is cut exactly at the superblock size.
    pub(crate) fn raw(&mut self, mut bytes: &[u8]) {
        while !bytes.is_empty() {
            let room = if self.data.len() < self.sb {
                self.sb - self.data.len()
            } else {
                1
            };
            let k = room.min(bytes.len());
            self.data.extend_from_slice(&bytes[..k]);
            self.pending += k as u64;
            bytes = &bytes[k..];
            self.check_full();
        }
    }

    /// Try to take one LZF block whose header said `cl`, `dl`; `payload` is its `cl` bytes.
    /// Returns false (and changes nothing) when the payload does not decode, as d2p.exe does.
    /// The caller has checked `cl != 0`, `dl != 0` and `cl <= dl`.
    pub(crate) fn block(&mut self, payload: &[u8], dl: usize) -> bool {
        let cl = payload.len();
        if cl == dl {
            self.flush_pending();
            self.ctl.push(1);
            put_varint(&mut self.ctl, dl as u64);
            self.data.extend_from_slice(payload);
            self.lzf.compress(payload, &mut self.recomp);
            self.stats.raw += 1;
        } else {
            if !lzf::decompress(payload, dl, &mut self.scratch) {
                return false;
            }
            self.flush_pending();
            self.lzf.compress(&self.scratch, &mut self.recomp);
            if self.recomp[..] == payload[..] {
                self.ctl.push(2);
                put_varint(&mut self.ctl, dl as u64);
                self.stats.exact += 1;
            } else {
                let m = self.recomp.len().min(cl);
                let mut pre = 0;
                while pre < m && self.recomp[pre] == payload[pre] {
                    pre += 1;
                }
                let mut suf = 0;
                while suf < m - pre
                    && self.recomp[self.recomp.len() - 1 - suf] == payload[cl - 1 - suf]
                {
                    suf += 1;
                }
                self.ctl.push(3);
                put_varint(&mut self.ctl, dl as u64);
                put_varint(&mut self.ctl, pre as u64);
                put_varint(&mut self.ctl, suf as u64);
                put_varint(&mut self.ctl, (cl - pre - suf) as u64);
                self.ctl.extend_from_slice(&payload[pre..cl - suf]);
                self.stats.patched += 1;
            }
            self.data.extend_from_slice(&self.scratch);
        }
        self.stats.blocks += 1;
        self.check_full();
        true
    }

    pub(crate) fn finish(mut self) -> Stats {
        self.flush();
        self.out.extend_from_slice(&0u32.to_le_bytes());
        self.stats
    }
}

#[inline]
pub(crate) fn header(b: &[u8]) -> (usize, usize) {
    (
        u16::from_be_bytes([b[0], b[1]]) as usize,
        u16::from_be_bytes([b[2], b[3]]) as usize,
    )
}

/// `d2p e` without `-toc`: scan for LZF blocks anywhere in the input.
///
/// At each position a block header `u16be cl, u16be dl` is tried; it is taken when
/// `0 < cl <= dl`, the `cl` bytes are present and decode to exactly `dl` bytes. Otherwise one
/// byte is copied as it is and the scan moves on by one.
pub fn encode(input: &[u8], superblock: usize, out: &mut Vec<u8>) -> Stats {
    let mut w = Writer::new(out, superblock);
    let n = input.len();
    let mut pos = 0;
    while pos < n {
        let rem = n - pos;
        if rem < 4 {
            w.raw(&input[pos..]);
            break;
        }
        let (cl, dl) = header(&input[pos..]);
        if cl != 0
            && dl != 0
            && cl <= dl
            && cl + 4 <= rem
            && w.block(&input[pos + 4..pos + 4 + cl], dl)
        {
            pos += 4 + cl;
        } else {
            w.raw(&input[pos..pos + 1]);
            pos += 1;
        }
    }
    w.finish()
}

/// Why `d2p d` refused its input. d2p.exe prints one of three messages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodeError {
    /// "d2p d: bad format (need D2P)"
    BadFormat,
    /// "d2p d: unexpected end of data"
    UnexpectedEnd,
    /// "d2p d: bad control data"
    BadControl,
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            DecodeError::BadFormat => "d2p d: bad format (need D2P)",
            DecodeError::UnexpectedEnd => "d2p d: unexpected end of data",
            DecodeError::BadControl => "d2p d: bad control data",
        })
    }
}

impl std::error::Error for DecodeError {}

struct Cursor<'a> {
    b: &'a [u8],
    p: usize,
}

impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], DecodeError> {
        if self.b.len() - self.p < n {
            return Err(DecodeError::UnexpectedEnd);
        }
        let s = &self.b[self.p..self.p + n];
        self.p += n;
        Ok(s)
    }
}

fn get_varint(ctl: &[u8], p: &mut usize) -> Result<u64, DecodeError> {
    let mut x = 0u64;
    let mut sh = 0u32;
    loop {
        if *p >= ctl.len() || sh > 0x38 {
            return Err(DecodeError::BadControl);
        }
        let b = ctl[*p];
        *p += 1;
        x |= u64::from(b & 0x7f) << sh;
        if b & 0x80 == 0 {
            return Ok(x);
        }
        sh += 7;
    }
}

/// `d2p d`: rebuild the original from a D2P stream. Output written before an error stays in
/// `out`, as d2p.exe has written it to stdout by then.
pub fn decode(input: &[u8], out: &mut Vec<u8>) -> Result<(), DecodeError> {
    if input.len() < 4 || input[..4] != MAGIC {
        return Err(DecodeError::BadFormat);
    }
    let mut cur = Cursor { b: input, p: 4 };
    let mut lzf = Compressor::new();
    let mut c = Vec::new();
    loop {
        let len = cur.take(4)?;
        let ctl_len = u32::from_le_bytes([len[0], len[1], len[2], len[3]]) as usize;
        if ctl_len == 0 {
            return Ok(());
        }
        let ctl = cur.take(ctl_len)?;
        let mut p = 0;
        while p < ctl.len() {
            let op = ctl[p];
            p += 1;
            match op {
                0 => {
                    let n = get_varint(ctl, &mut p)?;
                    // d2p.exe copies in 1 MiB pieces; a short input fails at the piece it misses.
                    let mut left = n;
                    while left != 0 {
                        let k = left.min(0x10_0000) as usize;
                        let s = cur.take(k)?;
                        out.extend_from_slice(s);
                        left -= k as u64;
                    }
                }
                1 => {
                    let n = get_varint(ctl, &mut p)?;
                    if n > 0xffff {
                        return Err(DecodeError::BadControl);
                    }
                    let n = n as usize;
                    let s = cur.take(n)?;
                    out.extend_from_slice(&(n as u16).to_be_bytes());
                    out.extend_from_slice(&(n as u16).to_be_bytes());
                    out.extend_from_slice(s);
                    lzf.compress(s, &mut c);
                }
                2 | 3 => {
                    let n = get_varint(ctl, &mut p)?;
                    let (pre, suf, mid) = if op == 3 {
                        let pre = get_varint(ctl, &mut p)?;
                        let suf = get_varint(ctl, &mut p)?;
                        let mid = get_varint(ctl, &mut p)?;
                        // d2p.exe: mid + position <= ctl length
                        if (p as u64)
                            .checked_add(mid)
                            .map_or(true, |e| e > ctl.len() as u64)
                        {
                            return Err(DecodeError::BadControl);
                        }
                        (pre, suf, mid as usize)
                    } else {
                        (0, 0, 0)
                    };
                    let midb = &ctl[p..p + mid];
                    p += mid;
                    if n >= 0x10000 {
                        return Err(DecodeError::BadControl);
                    }
                    let n = n as usize;
                    let s = cur.take(n)?;
                    lzf.compress(s, &mut c);
                    if op == 2 {
                        out.extend_from_slice(&(c.len() as u16).to_be_bytes());
                        out.extend_from_slice(&(n as u16).to_be_bytes());
                        out.extend_from_slice(&c);
                    } else {
                        if (c.len() as u64) < pre.saturating_add(suf) {
                            return Err(DecodeError::BadControl);
                        }
                        let (pre, suf) = (pre as usize, suf as usize);
                        let cl = mid + pre + suf;
                        out.extend_from_slice(&(cl as u16).to_be_bytes());
                        out.extend_from_slice(&(n as u16).to_be_bytes());
                        out.extend_from_slice(&c[..pre]);
                        out.extend_from_slice(midb);
                        out.extend_from_slice(&c[c.len() - suf..]);
                    }
                }
                _ => return Err(DecodeError::BadControl),
            }
        }
    }
}
