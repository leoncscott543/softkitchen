#!/usr/bin/env bash
# Run at repository root on Linux x86-64 with Zig and cargo-zigbuild on PATH.
set -euo pipefail
target=x86_64-unknown-linux-gnu
out="${CARGO_TARGET_DIR:-target}/$target/release"
cargo zigbuild --locked --release --target "$target.2.28" \
    --features c-abi --bin halo --example halo_abi
zig cc -target x86_64-linux-gnu.2.28 -O3 -std=c11 -Wall -Wextra -Werror \
    halo/abi/check.c -L"$out/examples" -lhalo_abi -o "$out/check-halo-abi"

scratch=$(mktemp -d)
trap 'rm -f "$scratch/tree/a.bin" "$scratch/tree/b.bin" "$scratch/fixture.core.halo"
      rmdir "$scratch/tree" "$scratch"' EXIT
mkdir "$scratch/tree"
dd if=/dev/zero bs=65536 count=2 status=none > "$scratch/tree/a.bin"
printf 'end' >> "$scratch/tree/a.bin"
cp "$scratch/tree/a.bin" "$scratch/tree/b.bin"
"$out/halo" --core --once --query "kind=file" --save "$scratch/fixture.core.halo" "$scratch/tree"
LD_LIBRARY_PATH="$out/examples${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}" \
    "$out/check-halo-abi" "$scratch/fixture.core.halo"
