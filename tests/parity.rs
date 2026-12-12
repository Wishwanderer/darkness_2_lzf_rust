//! Byte-exact parity with d2p.exe.
//!
//! `vectors/manifest.tsv` holds, for each synthetic input of `d2p::synth`, the SHA-256 of the
//! stream d2p.exe wrote for it (recorded by `tools/record_vectors.sh`). This test regenerates
//! each input, checks it is the input d2p.exe saw, encodes it, checks the stream against
//! d2p.exe's, and decodes it back.
//!
//! With `D2P_SAMPLES=<dir>` set, every file in `vectors/samples.tsv` found in that directory is
//! checked as well: the real game caches are not in the repository.

use sha2::{Digest, Sha256};
use std::collections::HashMap;

fn hex(b: &[u8]) -> String {
    Sha256::digest(b)
        .iter()
        .map(|x| format!("{x:02x}"))
        .collect()
}

fn rows(path: &str) -> Vec<Vec<String>> {
    let text = std::fs::read_to_string(path).unwrap();
    text.lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .map(|l| l.split('\t').map(str::to_owned).collect())
        .collect()
}

#[test]
fn synthetic_vectors_match_d2p_exe() {
    let m: HashMap<String, Vec<String>> =
        rows(concat!(env!("CARGO_MANIFEST_DIR"), "/vectors/manifest.tsv"))
            .into_iter()
            .map(|f| (f[0].clone(), f))
            .collect();
    let all = d2p::synth::all();
    assert_eq!(
        all.len(),
        m.len(),
        "manifest and generator disagree on the vector list"
    );
    for (name, input, toc, mb) in all {
        let f = &m[name];
        assert_eq!(f[1], mb.to_string(), "{name}: superblock");
        assert_eq!(
            hex(&input),
            f[2],
            "{name}: generated input differs from the recorded one"
        );
        let mut out = Vec::new();
        match &toc {
            None => {
                d2p::encode(&input, mb << 20, &mut out);
            }
            Some(t) => {
                d2p::toc::encode(&input, t, mb << 20, &mut out).unwrap();
            }
        }
        assert_eq!(out.len().to_string(), f[5], "{name}: stream length");
        assert_eq!(hex(&out), f[4], "{name}: stream differs from d2p.exe");
        let mut back = Vec::new();
        d2p::decode(&out, &mut back).unwrap();
        assert!(back == input, "{name}: round trip");
    }
}

#[test]
fn real_samples_match_d2p_exe() {
    let Ok(dir) = std::env::var("D2P_SAMPLES") else {
        eprintln!("D2P_SAMPLES not set: real-sample parity skipped");
        return;
    };
    let m = rows(concat!(env!("CARGO_MANIFEST_DIR"), "/vectors/samples.tsv"));
    let mut checked = 0;
    for f in &m {
        // name  mode  superblock_mib  toc  input_sha256  d2p_sha256
        let p = std::path::Path::new(&dir).join(&f[0]);
        let Ok(input) = std::fs::read(&p) else {
            continue;
        };
        if hex(&input) != f[4] {
            continue;
        }
        let mb: usize = f[2].parse().unwrap();
        let mut out = Vec::new();
        if f[3] == "-" {
            d2p::encode(&input, mb << 20, &mut out);
        } else {
            let Ok(t) = std::fs::read(std::path::Path::new(&dir).join(&f[3])) else {
                continue;
            };
            d2p::toc::encode(&input, &t, mb << 20, &mut out).unwrap();
        }
        assert_eq!(
            hex(&out),
            f[5],
            "{} ({}, -b {}, toc {})",
            f[0],
            f[1],
            f[2],
            f[3]
        );
        let mut back = Vec::new();
        d2p::decode(&out, &mut back).unwrap();
        assert!(back == input);
        checked += 1;
    }
    eprintln!("{checked} real-sample cases checked");
}
