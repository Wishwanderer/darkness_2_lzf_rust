#!/bin/sh
# Record d2p.exe's output for the synthetic vectors into vectors/manifest.tsv.
#
#   tools/record_vectors.sh /path/to/d2p.exe
#
# Runs d2p.exe under Wine on Linux (or natively under MSYS/Cygwin when `wine` is absent).
# Wine is started with a clean environment: on some hosts a long environment block makes
# Wine 9 abort at start-up ("free(): invalid pointer").
set -eu
EXE=${1:?usage: record_vectors.sh path/to/d2p.exe}
ROOT=$(cd "$(dirname "$0")/.." && pwd)
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
run() {
  if command -v wine >/dev/null 2>&1; then
    env -i PATH=/usr/bin:/bin HOME="$WORK" WINEPREFIX="${WINEPREFIX:-$HOME/.wine-d2p}" WINEDEBUG=-all wine "$EXE" "$@"
  else
    "$EXE" "$@"
  fi
}
cargo run -q --release --manifest-path "$ROOT/Cargo.toml" --example gen_vectors -- "$WORK/in" > "$WORK/list"
OUT="$ROOT/vectors/manifest.tsv"
printf '# name\tsuperblock_mib\tinput_sha256\tinput_len\td2p_sha256\td2p_len\n' > "$OUT"
while read -r name mb; do
  in="$WORK/in/$name.bin"
  if [ -f "$WORK/in/$name.toc" ]; then
    run e -b "$mb" -toc "$WORK/in/$name.toc" "$in" "$WORK/out" 2>/dev/null
  else
    run e -b "$mb" "$in" "$WORK/out" 2>/dev/null
  fi
  run d -p0 "$WORK/out" "$WORK/rt" 2>/dev/null
  cmp -s "$in" "$WORK/rt" || { echo "d2p.exe round trip failed on $name" >&2; exit 1; }
  printf '%s\t%s\t%s\t%s\t%s\t%s\n' "$name" "$mb" \
    "$(sha256sum < "$in" | cut -d' ' -f1)" "$(wc -c < "$in" | tr -d ' ')" \
    "$(sha256sum < "$WORK/out" | cut -d' ' -f1)" "$(wc -c < "$WORK/out" | tr -d ' ')" >> "$OUT"
done < "$WORK/list"
cat "$OUT"
