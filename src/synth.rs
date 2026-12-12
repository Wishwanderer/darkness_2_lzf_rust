//! Deterministic synthetic inputs for the parity vectors (no game data in them).
//! Shared by `examples/gen_vectors.rs` and the tests.

use crate::lzf::Compressor;

/// xorshift64*, so the vectors do not depend on any crate.
pub struct Rng(pub u64);
impl Rng {
    pub fn next_u64(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    pub fn below(&mut self, n: u64) -> u64 {
        self.next_u64() % n
    }
}

/// Text-like data with repeats, so that it compresses with matches of all lengths.
pub fn plain(r: &mut Rng, n: usize) -> Vec<u8> {
    const WORDS: &[&str] = &[
        "Name=",
        "Loop=0",
        "Fsms/",
        "Root",
        "Instance=",
        "{",
        "}",
        "\n",
        "  ",
        "0.000000",
        "Material",
        "Shadow",
        "/EE/Anim",
        "Generic",
        "=",
        ",",
        "1",
        "fsm",
        "Chevron",
        "Depth",
    ];
    let mut v = Vec::with_capacity(n);
    while v.len() < n {
        match r.below(10) {
            0..=6 => v.extend_from_slice(WORDS[r.below(WORDS.len() as u64) as usize].as_bytes()),
            7 => {
                let k = 1 + r.below(40) as usize;
                for _ in 0..k {
                    v.push(r.next_u64() as u8);
                }
            }
            8 => {
                let k = 1 + r.below(300) as usize;
                let b = r.next_u64() as u8;
                v.extend(std::iter::repeat(b).take(k));
            }
            _ => {
                if v.len() > 10 {
                    let back = 1 + r.below(v.len().min(9000) as u64) as usize;
                    let k = 1 + r.below(280) as usize;
                    let s = v.len() - back;
                    for i in 0..k {
                        let b = v[s + i % back];
                        v.push(b);
                    }
                }
            }
        }
    }
    v.truncate(n);
    v
}

fn block(out: &mut Vec<u8>, payload: &[u8], dl: usize) {
    out.extend_from_slice(&(payload.len() as u16).to_be_bytes());
    out.extend_from_slice(&(dl as u16).to_be_bytes());
    out.extend_from_slice(payload);
}

fn literal_only(d: &[u8]) -> Vec<u8> {
    let mut o = Vec::new();
    for c in d.chunks(32) {
        o.push((c.len() - 1) as u8);
        o.extend_from_slice(c);
    }
    o
}

/// One cache-like stream. `kind` picks the mix.
pub fn cache(seed: u64, kind: u32, blocks: usize) -> Vec<u8> {
    let mut r = Rng(seed | 1);
    let mut shared = Compressor::new(); // a "game" whose table runs on, as d2p assumes
    let mut out = Vec::new();
    let mut z = Vec::new();
    for _ in 0..blocks {
        let dl = match r.below(4) {
            0 => 0x4000,
            1 => 1 + r.below(0x10000 - 1) as usize,
            2 => 1 + r.below(64) as usize,
            _ => 0xffff,
        };
        let d = plain(&mut r, dl);
        let pick = if kind == 0 { 0 } else { r.below(10) };
        match pick {
            0..=4 => {
                shared.compress(&d, &mut z);
                if z.len() <= 0xffff && z.len() <= dl {
                    block(&mut out, &z, dl);
                } else {
                    block(&mut out, &d, dl);
                }
            }
            5 => {
                // fresh table: d2p recompresses differently, a patched block
                let mut c = Compressor::new();
                c.compress(&d, &mut z);
                if z.len() <= dl {
                    block(&mut out, &z, dl);
                }
            }
            6 => {
                let l = literal_only(&d);
                if l.len() <= 0xffff && l.len() <= dl {
                    block(&mut out, &l, dl);
                }
            }
            7 => block(&mut out, &d[..d.len().min(0xffff)], d.len().min(0xffff)), // stored
            8 => {
                shared.compress(&d, &mut z);
                if !z.is_empty() {
                    let i = r.below(z.len() as u64) as usize;
                    z[i] ^= 1 << r.below(8);
                }
                if z.len() <= dl {
                    block(&mut out, &z, dl); // likely corrupt: scanned as other bytes
                }
            }
            _ => {
                let k = r.below(64) as usize;
                for _ in 0..k {
                    out.push(r.next_u64() as u8);
                }
                if r.below(3) == 0 {
                    out.extend_from_slice(&[0; 37]);
                }
            }
        }
    }
    out
}

/// A toc for `data`, built by walking its block chain from 0, with stored entries, overlaps,
/// directories and an entry past the end.
pub fn toc_for(data: &[u8], seed: u64) -> Vec<u8> {
    let mut r = Rng(seed | 1);
    let mut ents: Vec<(u64, u32, u32)> = Vec::new();
    let mut p = 0usize;
    while p + 4 <= data.len() {
        let start = p;
        let n = 1 + r.below(4);
        let mut k = 0;
        while k < n && p + 4 <= data.len() {
            let cl = u16::from_be_bytes([data[p], data[p + 1]]) as usize;
            if cl == 0 || p + 4 + cl > data.len() {
                break;
            }
            p += 4 + cl;
            k += 1;
        }
        if p == start {
            p += 1 + r.below(16) as usize;
            continue;
        }
        let len = (p - start) as u32;
        match r.below(12) {
            0 => ents.push((start as u64, len, len)),
            1 => ents.push((start as u64 + 1, len, len + 9)),
            2 => {
                ents.push((start as u64, len, len + 100));
                ents.push((start.saturating_sub(17) as u64, 40, 50));
            }
            3 => ents.push((u64::MAX, 5, 5)),
            4 => ents.push((start as u64, 0, 0)),
            _ => ents.push((start as u64, len, len + 1 + r.below(5000) as u32)),
        }
    }
    ents.push((data.len() as u64 - 3, 100, 200));
    let mut t = Vec::new();
    t.extend_from_slice(&0x1867_c64eu32.to_le_bytes());
    t.extend_from_slice(&0x10u32.to_le_bytes());
    for (o, c, u) in ents {
        let mut e = [0u8; 0x60];
        e[0..8].copy_from_slice(&o.to_le_bytes());
        e[0x10..0x14].copy_from_slice(&c.to_le_bytes());
        e[0x14..0x18].copy_from_slice(&u.to_le_bytes());
        e[0x20..0x26].copy_from_slice(b"entry\0");
        t.extend_from_slice(&e);
    }
    t
}

/// One synthetic vector: (name, input, toc, superblock MiB).
pub type Vector = (&'static str, Vec<u8>, Option<Vec<u8>>, usize);

/// Every synthetic vector.
pub fn all() -> Vec<Vector> {
    let mut v: Vec<Vector> = vec![
        ("e00_empty", b"".to_vec(), None, 32),
        ("e01_one", b"\x00".to_vec(), None, 32),
        ("e02_three", b"\x00\x01\x00".to_vec(), None, 32),
        ("e03_header_only", b"\x00\x01\x00\x01".to_vec(), None, 32),
        ("e04_stored_one", b"\x00\x01\x00\x01A".to_vec(), None, 32),
        ("e05_cl_gt_dl", b"\x00\x02\x00\x01AB".to_vec(), None, 32),
        ("e06_zeros", vec![0u8; 4096], None, 32),
        ("s00_exact", cache(11, 0, 40), None, 32),
        ("s01_mixed", cache(22, 1, 60), None, 32),
        ("s02_mixed", cache(33, 1, 120), None, 32),
        ("s03_mixed_b1", cache(44, 1, 400), None, 1),
    ];
    let t = cache(55, 1, 80);
    let toc = toc_for(&t, 56);
    v.push(("t00_toc", t, Some(toc), 32));
    let t = cache(66, 0, 300);
    let toc = toc_for(&t, 67);
    v.push(("t01_toc_b1", t, Some(toc), 1));
    v
}
