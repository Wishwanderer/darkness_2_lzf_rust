//! The encoder's output does not depend on the table's history: fuzz it.
use d2p::lzf::Compressor;
fn main() {
    let mut s: u64 = 0x9e3779b97f4a7c15;
    let mut rnd = || {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        s
    };
    let (mut z1, mut z2) = (Vec::new(), Vec::new());
    let mut shared = Compressor::new();
    for i in 0..200_000u32 {
        let n = (rnd() % 3000) as usize + 1;
        let alpha = rnd() % 6 + 2; // small alphabets: many repeats and collisions
        let d: Vec<u8> = (0..n).map(|_| (rnd() % alpha) as u8).collect();
        shared.compress(&d, &mut z1);
        Compressor::new().compress(&d, &mut z2);
        assert_eq!(z1, z2, "case {i}");
    }
    println!("200000 blocks: carried table == fresh table");
}
