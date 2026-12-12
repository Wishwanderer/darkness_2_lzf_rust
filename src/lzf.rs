//! The LZF variant that d2p.exe (and, as far as it reproduces, the game) uses.
//!
//! Stream syntax is plain liblzf: a control byte `c`
//! * `c < 0x20`: a literal run of `c + 1` bytes follows;
//! * otherwise a back reference of length `(c >> 5) + 2` (when `c >> 5 == 7` one more byte
//!   follows and is added to 7), and offset `((c & 0x1f) << 8 | next) + 1` behind the output
//!   position.
//!
//! What makes the encoder specific, and what byte-exact reproduction depends on:
//! * the hash of the rolling 32-bit window `v` is `(((v >> 5) ^ v) >> 3) - 5 * v` (wrapping),
//!   masked to 16 bits, into a table of 65536 `u32` positions. Only the low 24 bits of `v`
//!   (the three bytes at the position) reach the result;
//! * d2p.exe never clears the table (a global, alive for the whole run, holding positions
//!   relative to whichever block was being compressed). That history **cannot change the
//!   output**: a stale entry `r` is only used if the three bytes at `r` equal those at the
//!   current position, but then position `r` of the current block, already visited, hashed to
//!   the same slot and overwrote it. So each block's output depends on the block alone, and
//!   [`Compressor`] may be reused or made fresh at will (tested below and in
//!   `examples/history_fuzz.rs`);
//! * a table entry of 0 means "empty", so position 0 is never a match source;
//! * the longest match is 264 bytes (`0x108`), the farthest offset 8192 (`off < 0x2000`);
//! * after a match every position inside it is hashed (no "ultra fast" skipping);
//! * literal runs are flushed at 32 bytes.
//!
//! Reverse-engineered from `d2p.exe` `FUN_140006550` (compressor) and the inlined decoder in
//! `FUN_1400036e0`; see `docs/RE_NOTES.md`.

/// Number of entries of the hash table.
pub const HSIZE: usize = 1 << 16;
/// Longest match the encoder emits, in bytes.
pub const MAX_MATCH: usize = 0x108;
/// Window: offsets (distance - 1) must be below this.
pub const MAX_OFF: usize = 0x2000;

#[inline(always)]
fn hash(v: u32) -> usize {
    ((((v >> 5) ^ v) >> 3).wrapping_sub(v.wrapping_mul(5)) & 0xffff) as usize
}

/// The compressor with its persistent hash table.
#[derive(Clone)]
pub struct Compressor {
    table: Box<[u32]>,
}

impl Default for Compressor {
    fn default() -> Self {
        Self::new()
    }
}

impl Compressor {
    /// A compressor whose table is all zero, as in a fresh d2p.exe process.
    pub fn new() -> Self {
        Compressor {
            table: vec![0u32; HSIZE].into_boxed_slice(),
        }
    }

    /// Compress `input` into `out` (cleared first), updating the table.
    pub fn compress(&mut self, input: &[u8], out: &mut Vec<u8>) {
        out.clear();
        let n = input.len();
        if n == 0 {
            return;
        }
        let mut lit = [0u8; 32];
        let mut nlit = 0usize;
        let mut ip = 0usize;

        macro_rules! push_lit {
            ($b:expr) => {{
                lit[nlit] = $b;
                nlit += 1;
                if nlit == 32 {
                    out.push(31);
                    out.extend_from_slice(&lit);
                    nlit = 0;
                }
            }};
        }

        if n >= 3 {
            let lim = n - 2;
            let t = &mut self.table;
            let mut v: u32 = (u32::from(input[0]) << 8) | u32::from(input[1]);
            while ip < lim {
                v = (v << 8) | u32::from(input[ip + 2]);
                let h = hash(v);
                let r = t[h] as usize;
                t[h] = ip as u32;
                let off = ip.wrapping_sub(1).wrapping_sub(r);
                if off < MAX_OFF
                    && r != 0
                    && input[r] == input[ip]
                    && input[r + 1] == input[ip + 1]
                    && input[r + 2] == input[ip + 2]
                {
                    let maxl = core::cmp::min(MAX_MATCH, n - ip - 2);
                    // l + 1 bytes match
                    let mut l = 2usize;
                    loop {
                        let k = l + 1;
                        if maxl <= k || input[r + k] != input[ip + k] {
                            break;
                        }
                        l = k;
                    }
                    if nlit != 0 {
                        out.push((nlit - 1) as u8);
                        out.extend_from_slice(&lit[..nlit]);
                        nlit = 0;
                    }
                    let len = l - 1; // matched - 2
                    let hi = (off >> 8) as u8;
                    if len < 7 {
                        out.push(hi.wrapping_add((len as u8).wrapping_mul(0x20)));
                    } else {
                        out.push(hi.wrapping_add(0xe0));
                        out.push((len - 7) as u8);
                    }
                    out.push(off as u8);
                    ip += 1 + l;
                    if ip >= lim {
                        break;
                    }
                    ip -= l;
                    for _ in 0..l {
                        v = (v << 8) | u32::from(input[ip + 2]);
                        t[hash(v)] = ip as u32;
                        ip += 1;
                    }
                } else {
                    push_lit!(input[ip]);
                    ip += 1;
                }
            }
        }
        while ip < n {
            push_lit!(input[ip]);
            ip += 1;
        }
        if nlit != 0 {
            out.push((nlit - 1) as u8);
            out.extend_from_slice(&lit[..nlit]);
        }
    }
}

/// Strict decoder: `input` must decode to exactly `dl` bytes, with every back reference inside
/// the output and every run inside the input, as d2p.exe checks before it accepts a block.
pub fn decompress(input: &[u8], dl: usize, out: &mut Vec<u8>) -> bool {
    out.clear();
    out.resize(dl, 0);
    let cl = input.len();
    let mut ip = 0usize;
    let mut op = 0usize;
    while ip < cl {
        let c = input[ip] as usize;
        if c < 0x20 {
            let run = c + 1;
            if ip + run + 1 > cl || op + run > dl {
                return false;
            }
            out[op..op + run].copy_from_slice(&input[ip + 1..ip + 1 + run]);
            ip += run + 1;
            op += run;
        } else {
            let mut len = c >> 5;
            let mut p = ip + 1;
            if len == 7 {
                if p >= cl {
                    return false;
                }
                len += input[p] as usize;
                p += 1;
            }
            if p >= cl {
                return false;
            }
            let off = ((c & 0x1f) << 8) | input[p] as usize;
            if op < off + 1 || op + len + 2 > dl {
                return false;
            }
            let src = op - off - 1;
            for i in 0..len + 2 {
                out[op + i] = out[src + i];
            }
            ip = p + 1;
            op += len + 2;
        }
    }
    op == dl
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_does_not_matter() {
        let mut s: u64 = 0x2545_f491_4f6c_dd1d;
        let mut rnd = || {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            s
        };
        let mut shared = Compressor::new();
        let (mut a, mut b) = (Vec::new(), Vec::new());
        for _ in 0..2000 {
            let n = (rnd() % 2000) as usize + 1;
            let k = rnd() % 5 + 2;
            let d: Vec<u8> = (0..n).map(|_| (rnd() % k) as u8).collect();
            shared.compress(&d, &mut a);
            Compressor::new().compress(&d, &mut b);
            assert_eq!(a, b);
        }
    }

    #[test]
    fn roundtrip_small() {
        let mut c = Compressor::new();
        let mut z = Vec::new();
        let mut d = Vec::new();
        for s in [
            &b""[..],
            b"a",
            b"ab",
            b"abc",
            b"abcabcabcabcabcabc",
            &[0u8; 1000],
        ] {
            c.compress(s, &mut z);
            if s.is_empty() {
                assert!(z.is_empty());
                continue;
            }
            assert!(decompress(&z, s.len(), &mut d));
            assert_eq!(&d[..], s);
        }
    }
}
