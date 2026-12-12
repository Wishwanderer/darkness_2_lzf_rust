# Reverse-engineering notes: d2p.exe

## The binary

| | |
|---|---|
| File | `d2p.exe` from `d2p.rar` (with `arc.ini`), 218 624 bytes |
| SHA-256 | `eada6e41acd83cf220d705e6dab252420458bdc5f0cd07d3f21304dfeaa6eddc` (`arc.ini`: `3d57891b85c21937791595b7a647ee5c7a914e4a18db9a857679c13c4531baf6`) |
| Type | PE32+ x86-64 console, MSVC (static CRT), image base `0x140000000`, entry RVA `0x9230` |
| Banner | "D2P - The Darkness II Evolution Engine precompressor" |
| Imports | `KERNEL32.dll` only (CRT, console, threads for the progress line) |

`arc.ini` registers it as a FreeArc external compressor:

```ini
[External compressor:d2p]
header    = 0
packcmd   = d2p e <stdin> <stdout>
unpackcmd = d2p d <stdin> <stdout>
```

## Tools and method

* Ghidra 11.4.2 headless (auto-analysis, then a script that decompiles every function to C).
* `objdump -d -M intel` for the instructions behind the decompiler where it mattered (the hash,
  the table's references).
* Wine 9.0 to run the original. Wine must be started with a clean environment
  (`env -i PATH=/usr/bin:/bin HOME=... WINEPREFIX=... wine d2p.exe ...`): on the analysis host
  a large environment block made Wine abort in `__wine_main` with `free(): invalid pointer`.
* Differential testing: the Rust port and d2p.exe on the same inputs, outputs compared with
  `cmp`.

## Function map

The application is the code from `0x140001010` to `0x1400078b0`; the rest is the MSVC CRT.

| Address | Role |
|---|---|
| `0x1400073e0` | `main`: options `-v`, `-p0`, `-p1`, `-b N`, `-toc X`, `-h`/`-?`/`--help`; up to 3 positionals (mode, in, out); sets binary mode, 4 MiB stdout buffer; dispatches |
| `0x140004ac0` | `e` scan mode (section 4 of FORMAT.md), the raw-byte path and superblock flush inlined |
| `0x1400051d0` | `e -toc` mode (section 5) |
| `0x140006110` | reads and validates the `.toc`, builds, sorts and de-overlaps the entry list |
| `0x140002b40` | `std::sort` of the entries; comparator: offset `<`, then length `>` |
| `0x1400036e0` | one block: stored (op 1), or strict LZF decode, re-encode, compare, op 2 or op 3 with prefix/suffix |
| `0x140006550` | the LZF encoder; hash table is the global at `0x140033dc0` (`0x10000 * u32`) |
| `0x140003a60` | `d` decoder, with the progress thread (`0x140001730`) |
| `0x140004a40` | writes the pending op 0 into `ctl` |
| `0x140005f70` | superblock flush: pending op 0, `u32le len(ctl)`, `ctl`, `data` |
| `0x140006a30` | copies `n` input bytes as other bytes, in pieces up to the superblock limit |
| `0x140006cd0` | LEB128 writer |
| `0x1400072f0` | `u32le` writer (byte by byte with `fputc`) |
| `0x140005cd0`, `0x140006d60` | `-v` diagnostics: unparsed regions, reasons, size classes |
| `0x140033000` | global superblock size, `32 << 20` by default, `-b` sets `clamp(atoi, 1, 1024) << 20` |
| `0x140025640` | the magic `D2P\x03` |

## Findings that matter for exactness

1. **The encoder's hash table is never cleared, and that does not matter.** It is a
   zero-initialised global that only `0x140006550` touches (three `lea` of `0x140033dc0`, all in
   that function), and d2p also runs the encoder on stored blocks to keep it in step. But the
   hash only sees three bytes (finding 2), every position is hashed, and a match needs those
   three bytes to repeat inside the block, so a stale entry is always overwritten before it
   could be used. A fresh table per block gives the same bytes: no difference on any block of
   the samples, nor on 200 000 random blocks (FORMAT.md 2.3).
2. **The hash** is `((v >> 5 ^ v) >> 3) - 5v`, 16 bits (instructions at `0x140006622..0x14000662f`):
   not liblzf's `IDX`. `v` is a 32-bit rolling window, but bits 24-31 never reach the 16-bit
   result, so it is a hash of the three bytes at the position.
3. **"Empty" is 0** (`test ecx, ecx` at `0x140006650`), so position 0 is never a match source.
4. **Patch encoding** keeps the longest common prefix, then the longest common suffix of what
   is left, and stores only the middle of the original block in `ctl`.
5. **Superblocks are cut at an exact size for other bytes** but after a whole block, so the
   cut depends on the order of appends; the flush check runs after every append.
6. **Scan mode** retries a header at every byte after a failure; `cl > dl` is never a block.
7. **Toc mode** marks entries cut by an overlap as stored, and does not run the encoder on
   stored entries (unlike stored blocks, op 1).
8. **Exit codes**: 0 for success and `--help`; 1 for usage and file errors; 2/3/4 for the
   three decode errors.

## What is not reproduced

* The `-v` diagnostics and the `d` progress line (stderr only; they do not affect output).
* The order of two toc entries with the same offset and length but different `usize`
  (MSVC's unstable sort); no real toc is expected to have them.

## Verification so far

All byte-exact against d2p.exe (encode output compared; decode output and the error message
and exit code compared):

* 4 real `.cache` samples (7 MB to 61 MB), scan mode, `-b 32`, `-b 3`, `-b 1`;
* 6 real `.toc` x `.cache` pairings, toc mode, and one with `-b 1`;
* 126 synthetic scan inputs (sample slices, literal-only blocks, stored blocks, corrupted
  blocks, junk), random `-b 1`/`-b 2`;
* 40 synthetic tocs (overlaps, duplicates, directories, zero sizes, misaligned and overlong
  entries, entries past the end, trailing garbage);
* 171 corrupted D2P streams through `d`;
* the 13 vectors in `vectors/manifest.tsv`, kept as a test.
