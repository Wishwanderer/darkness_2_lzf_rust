# D2P format and the rules that make it byte-exact

This is the specification that the Rust code in `src/` implements. Every rule here was read
from `d2p.exe` (see [`RE_NOTES.md`](RE_NOTES.md) for the addresses) and is checked against it
by the parity tests.

## 1. What d2p does

The Darkness II (Evolution Engine) packs its assets into `.cache` files. A compressed asset is
a run of blocks, each `u16be cl, u16be dl` followed by `cl` bytes of LZF that expand to `dl`
bytes (`cl == dl` means the block is stored as it is). The game's `.toc` file says where each
asset is.

`d2p e` replaces every LZF block it can **re-create** with its expanded bytes, so that a
general-purpose compressor run afterwards (the `arc.ini` entry runs it as a FreeArc external
compressor) sees the real data. `d2p d` puts the blocks back, byte for byte.

## 2. The LZF dialect

Syntax: liblzf's. Control byte `c`:

| `c` | meaning |
|---|---|
| `0x00..0x1f` | literal run, `c + 1` bytes follow |
| `0x20..0xdf` | match, length `(c >> 5) + 2`, then one byte `lo`; distance `((c & 0x1f) << 8 \| lo) + 1` |
| `0xe0..0xff` | match, one byte `x`, length `x + 9`, then `lo` as above |

### 2.1 Strict decoding (what makes a block acceptable)

d2p accepts a block only if decoding consumes the `cl` bytes exactly and produces exactly `dl`
bytes, with:

* a literal run that would read past `cl` or write past `dl`: reject;
* a match whose length byte or offset byte is past `cl`: reject;
* a match reaching before the start of the output (`out_pos < distance`): reject;
* a match that would write past `dl`: reject;
* end of input with `out_pos != dl`: reject.

Matches may overlap their own output (byte-by-byte copy).

### 2.2 The encoder d2p uses to re-create blocks

* Rolling window: `v = (in[0] << 8) | in[1]`, then at each position `i`
  `v = (v << 8) | in[i + 2]` in 32-bit arithmetic (so `v` holds the last four bytes once it has
  seen them).
* Hash: `h = ((((v >> 5) ^ v) >> 3) - 5 * v) & 0xffff` (32-bit wrapping arithmetic).
* Table: 65536 `u32` entries holding positions **relative to the block being compressed**.
  `ref = table[h]; table[h] = i;`
* The table is **zero only at process start and is never cleared**. Every block the run
  compresses (in the order of the stream) leaves its positions in it, and a later block uses
  them when they pass the checks below. This is what most of the "exact" matches depend on.
* A match is taken at `i` when `i - 1 - ref < 0x2000` (unsigned, so `ref >= i` fails),
  `ref != 0` (0 is "empty", so position 0 is never a match source) and
  `in[ref..ref+3] == in[i..i+3]`.
* Length `m`: the common run at `ref` and `i`, capped at `max(3, min(264, n - i - 2))` bytes
  (the first three are already known to match). It is coded as `m - 2`.
* Pending literals are flushed before the match. Literal runs are flushed at 32.
* After a match of `m` bytes at `i`: if `i + m >= n - 2` stop the match loop; else hash and
  store every position `i + 1 .. i + m` (rolling `v` through them), and continue at `i + m`.
* The last two bytes (or the whole input when `n < 3`) are literals.

### 2.3 Which blocks run the encoder

The encoder (and so the table) is run, in stream order, on:

* every stored block (`cl == dl`), on its bytes, output discarded;
* every block that decoded, on its decoded bytes.

Blocks that fail to decode, "other bytes", and toc entries marked stored are **not** passed to
it. `d2p d` runs it on exactly the same sequence, so both sides keep the same table.

## 3. The D2P stream

```
stream     = magic, superblock*, u32le 0
magic      = "D2P" 0x03
superblock = u32le ctl_len (> 0), ctl[ctl_len], data
```

`data` is the concatenation of the payloads of the ops in `ctl`; its length is not stored.
Numbers in `ctl` are unsigned LEB128 (7 bits per byte, least significant first, at most 9 bytes
read: d2p stops at shift 63).

| op | fields | data | `d2p d` writes |
|---|---|---|---|
| `0` | `n` | `n` bytes | the `n` bytes |
| `1` | `n` (`<= 0xffff`) | `n` bytes `S` | `u16be n, u16be n, S`; then runs the encoder on `S` |
| `2` | `n` (`< 0x10000`) | `n` bytes `D` | `C = encode(D)`; `u16be len(C), u16be n, C` |
| `3` | `n, pre, suf, mid`, then `mid` bytes `M` in `ctl` | `n` bytes `D` | `C = encode(D)`; `u16be (pre+suf+mid), u16be n, C[..pre], M, C[len(C)-suf..]` |

For op 3 the encoder is to produce `C`, and `pre`/`suf` are the longest common prefix and then
the longest common suffix (over what is left) between `C` and the original block.

### 3.1 Superblocks

The encoder keeps `ctl`, `data` and a count of pending "other bytes".

* Pending other bytes are written as one op 0 just before the next block op, and at a flush.
* After **any** append, if `len(data) >= SB` the superblock is flushed: pending op 0, then
  `u32le len(ctl), ctl, data`.
* Other bytes are appended in pieces that never take `data` past `SB`, so a superblock made
  only of other bytes is exactly `SB` long. A block is appended whole, so a superblock ends
  with at most one block past `SB`.
* `SB` is `-b MB` MiB, 1..1024, default 32.

## 4. Scan mode (`d2p e`)

```
pos = 0
while pos < n:
    if n - pos < 4: other(in[pos..]); break
    cl, dl = u16be at pos, u16be at pos+2
    if cl == 0 or dl == 0 or cl > dl or pos + 4 + cl > n: other(1 byte); pos += 1; continue
    if cl == dl: op 1
    elif payload decodes to dl bytes (2.1): op 2 if encode(D) == payload else op 3
    else: other(1 byte); pos += 1; continue
    pos += 4 + cl
flush; write u32le 0
```

## 5. Toc mode (`d2p e -toc X.toc`)

### 5.1 The toc

* `u32le 0x1867C64E` at 0 (else "not a .toc file"), size at least 8.
* Entries of 0x60 bytes from offset 8, as long as a whole entry fits:
  `u64le offset` @0x00, `u32le csize` @0x10, `u32le usize` @0x14, name @0x20.
* Skipped: `offset == u64::MAX` (directories) and `csize == 0`.
* `stored = (csize == usize)`; length = `csize`.
* Sorted by offset ascending, then length descending (MSVC `std::sort`, not stable).
* Overlaps, walking in order with `end` = end of the last kept entry (0 at start):
  an entry ending at or before `end` is dropped; one starting before `end` is cut to start at
  `end` and becomes **stored**.

### 5.2 Encoding

For each entry in order:

1. Bytes from the current position up to its offset: other bytes. If the input ends first,
   stop (then to step 4, which copies nothing).
2. Stored: copy `len` bytes as other bytes. If the input ends first, stop (input short).
3. Compressed: read blocks while `pos < end`; stop at the first that fails any of: at least 4
   bytes left in the entry and in the input; `cl != 0`, `dl != 0`, `cl <= dl`; `4 + cl` bytes
   left in the entry and in the input; payload accepted as in scan mode. On a stop, the rest of
   the entry (as much as the input has) is copied as other bytes; if the input ends first, stop
   (input short).
4. Unless the input was short: everything after the last entry, as other bytes.

Then flush and `u32le 0`.

## 6. Decoding errors

| exit | message | when |
|---|---|---|
| 2 | `d2p d: bad format (need D2P)` | fewer than 4 bytes, or not `D2P\x03` |
| 3 | `d2p d: unexpected end of data` | a length, a `ctl` or data bytes past the end |
| 4 | `d2p d: bad control data` | unknown op, LEB128 past `ctl` or over 9 bytes, op 1 `n > 0xffff`, op 2/3 `n >= 0x10000`, op 3 `mid` past `ctl`, op 3 `pre + suf > len(C)` |

Bytes written before the error stay written (d2p.exe streams its output).
