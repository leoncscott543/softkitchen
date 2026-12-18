#!/usr/bin/env bash
# Linux x86-64. Use the same arguments as cosmocc 4.0.2 for a full C build.
# Install binutils-mingw-w64-x86-64, cpp, curl and patch. Set COSMOPOLITAN_SRC
# to a clean 4.0.2 source directory for offline builds.
set -euo pipefail
scripts=$(cd -- "$(dirname -- "$0")" && pwd)
cc=$(command -v cosmocc) || { echo "Put cosmocc 4.0.2 on PATH." >&2; exit 1; }
export HALO_CC_BIN
HALO_CC_BIN=$(dirname -- "$cc")
export HALO_SHELL_START
HALO_SHELL_START=$(cat "$scripts/portable.sh")
export HALO_CC_BUILD
HALO_CC_BUILD=$(mktemp -d)
trap 'rm -rf -- "$HALO_CC_BUILD"' EXIT

(
    cd "$HALO_CC_BUILD"
    mkdir -p ape tool/build/lib
    for path in ape/ape.S tool/build/{apelink.c,lib/lib.h,lib/parsesupportvector.c}; do
        if [[ -n ${COSMOPOLITAN_SRC:-} ]]; then
            cp "$COSMOPOLITAN_SRC/$path" "$path"
        else
            curl -fsSL --retry 3 "https://raw.githubusercontent.com/jart/cosmopolitan/4.0.2/$path" -o "$path"
        fi
    done
    sha256sum --quiet -c - <<'HASHES'
1fdfbed260bceba2779d964112d70fb732e6cd719120a97f1b4b9dada699b14b  ape/ape.S
b8292298048c2cefaa66f88ce3a42dd26236c3dd33c4c55c924d3a6808bcd9b3  tool/build/apelink.c
721720a315af170c9ba5fd990cd034f1fa7169cd44e4e16feff7c2ee2e217915  tool/build/lib/lib.h
d1ea19d95cca73a24c3ef00921ea3e4f13ec13308540483cf06a84ecd4bd2c1d  tool/build/lib/parsesupportvector.c
HASHES
    tr -d '\r' < "$scripts/cosmopolitan-icon.patch" | patch --quiet --batch -F0 -p1

    # GNU windres emits the directory, icon group and every PNG resolution.
    cp "$scripts/../halo/icon.ico" .
    echo '1 ICON "icon.ico"' > icon.rc
    x86_64-w64-mingw32-windres --preprocessor=cpp -O coff -i icon.rc -o icon.obj
    x86_64-w64-mingw32-objcopy -j .rsrc -O binary icon.obj icon.rsrc
    x86_64-linux-cosmo-cc -fno-pie -nostdinc -isystem "$HALO_CC_BIN/../include" \
        -D_COSMO_SOURCE -include libc/integral/normalize.inc -DAPE_RESOURCE_FILE='"icon.rsrc"' \
        -c ape/ape.S -o ape-icon.o
    cosmocc -D_COSMO_SOURCE -include stdbool.h -I. -Os -o apelink-icon.com \
        tool/build/apelink.c tool/build/lib/parsesupportvector.c

    # Redirect just this invocation's driver to our startup object and linker.
    # The installed SDK stays intact, including its normal final pecheck.
    # The generated driver expands these variables when it runs.
    # shellcheck disable=SC2016
    sed -e 's|^BIN=.*|BIN=$HALO_CC_BIN|' \
        -e 's|$LIB_X86_64/ape.o|$HALO_CC_BUILD/ape-icon.o|' \
        -e 's|"$BIN/apelink"|"$BIN/ape-x86_64.elf" "$HALO_CC_BUILD/apelink-icon.com" -S "$HALO_SHELL_START"|' \
        "$cc" > cosmocc-icon
)
sh "$HALO_CC_BUILD/cosmocc-icon" "$@"
