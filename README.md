# darkness_2_lzf_rust

Reverse-engineering record and byte-exact Rust reimplementation of **d2p.exe**, "D2P - The
Darkness II Evolution Engine precompressor": it expands the LZF blocks inside the game's
`.cache` files so that a stronger compressor can see the data, and rebuilds the original
files exactly.

The Rust code reproduces d2p.exe **byte for byte** in both directions: `e` writes the same
D2P stream, `d` rebuilds the same file, and errors give the same messages and exit codes.

| | |
|---|---|
| [`docs/FORMAT.md`](docs/FORMAT.md) | the specification: LZF dialect, encoder rules, D2P stream, scan and toc modes |
| [`docs/RE_NOTES.md`](docs/RE_NOTES.md) | how it was found: function map, findings, verification |
| `src/lzf.rs` | strict decoder and the stateful encoder |
| `src/container.rs` | D2P stream, scan-mode encoder, decoder |
| `src/toc.rs` | `.toc` parsing and toc-mode encoder |
| `src/main.rs` | a `d2p` command line compatible with the original |
| `vectors/` | SHA-256 of d2p.exe's output for synthetic inputs (`manifest.tsv`) and for the real samples (`samples.tsv`) |
| `tools/record_vectors.sh` | re-records `manifest.tsv` from d2p.exe (Wine on Linux) |

## Use

```sh
cargo build --release
target/release/d2p e B.Font.cache B.Font.d2p          # or: d2p e < in > out
target/release/d2p e -toc H.Misc.toc H.Misc.cache out.d2p
target/release/d2p d B.Font.d2p B.Font.cache
```

## Tests

```sh
cargo test --release                          # synthetic vectors vs d2p.exe's recorded output
D2P_SAMPLES=/path/to/caches cargo test --release   # plus the real samples in vectors/samples.tsv
```

CI runs the tests on Linux x86-64, Linux ARM64, Windows x86-64 and Windows x86 (32-bit).

The port into rxtool lives in the rxtool repository; this repository stays the reference.
