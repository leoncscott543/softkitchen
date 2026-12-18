#!/usr/bin/env bash
# Keep this compatible with Bash 3.2, including the system Bash on macOS.
set -eu

fail() {
    printf 'halo | %s\n' "$*" >&2
    exit 1
}

# Resolve links in PATH without changing the project directory seen by Halo.
script=${BASH_SOURCE[0]}
while [[ -L $script ]]; do
    link=$(readlink "$script")
    case $link in
        /*) script=$link ;;
        *)  script=$(dirname "$script")/$link ;;
    esac
done
root=$(CDPATH='' cd -P -- "$(dirname "$script")" && pwd)

system=$(uname -s)
machine=$(uname -m)
case $machine in
    amd64|AMD64|x64) cpu=x86_64 ;;
    i686|x86) cpu=i686 ;;
    arm64|ARM64) cpu=aarch64 ;;
    armv6l) cpu=arm ;;
    armv7l|armv8l) cpu=armv7 ;;
    riscv64) cpu=riscv64gc ;;
    *) cpu=$machine ;;
esac

if [[ $system == Linux ]]; then
    if [[ ${ANDROID_ROOT:-} == /system || $(uname -o 2>/dev/null || :) == Android ]]; then
        system=Android
    fi
    # A 64-bit kernel can be running a 32-bit userland.
    if [[ $(getconf LONG_BIT 2>/dev/null || :) == 32 ]]; then
        case $cpu in
            aarch64) cpu=armv7 ;;
            x86_64) cpu=i686 ;;
        esac
    fi
fi

suffix=
case "$system/$cpu" in
    Darwin/x86_64|Darwin/aarch64)
        targets=("$cpu-apple-darwin") ;;
    MINGW*/*|MSYS*/*|CYGWIN*/*)
        # Git Bash may itself be running under Windows emulation.
        case ${PROCESSOR_ARCHITEW6432:-${PROCESSOR_ARCHITECTURE:-}} in
            ARM64) cpu=aarch64 ;;
            AMD64) cpu=x86_64 ;;
        esac
        case $cpu in
            x86_64|i686) targets=("$cpu-pc-windows-msvc") ;;
            aarch64) targets=(aarch64-pc-windows-msvc aarch64-pc-windows-gnullvm) ;;
            *) fail "Unsupported Windows CPU ($machine)." ;;
        esac
        suffix=.exe ;;
    Android/armv7) targets=(armv7-linux-androideabi) ;;
    Android/aarch64|Android/i686|Android/x86_64)
        targets=("$cpu-linux-android") ;;
    Linux/arm|Linux/armv7)
        targets=("$cpu-unknown-linux-musleabihf") ;;
    Linux/i686|Linux/riscv64gc)
        targets=("$cpu-unknown-linux-musl") ;;
    Linux/x86_64|Linux/aarch64)
        # Prefer the GNU build on the CI glibc baseline or newer. The static
        # build works on older glibc and on systems with no libc probe.
        targets=("$cpu-unknown-linux-musl")
        libc=$(getconf GNU_LIBC_VERSION 2>/dev/null || :)
        if [[ $libc =~ ^glibc[[:space:]]+([0-9]+)\.([0-9]+) ]]; then
            if (( BASH_REMATCH[1] > 2 || (BASH_REMATCH[1] == 2 && BASH_REMATCH[2] >= 39) )); then
                targets=("$cpu-unknown-linux-gnu" "${targets[@]}")
            fi
        fi ;;
    *) fail "Unsupported system ($system $machine). No matching Halo build." ;;
esac

for target in "${targets[@]}"; do
    binary="$root/bin/halo-$target$suffix"
    if [[ -f $binary && -x $binary ]]; then
        exec "$binary" "$@"
    fi
done

# A source checkout can bootstrap its own native binary. The distributed
# launcher only runs the bundled files and never needs Rust or a network.
if [[ ${script##*/} == halo.sh && -f $root/halo/cli.rs && -f $root/Cargo.toml ]]; then
    for target in "${targets[@]}"; do
        binary="$root/target/$target/release/halo$suffix"
        if [[ -f $binary && -x $binary ]]; then
            exec "$binary" "$@"
        fi
    done
    command -v cargo >/dev/null || fail "Install Rust to build this checkout or run the standalone Halo.exe."
    host=$(rustc -vV | sed -n 's/^host: //p' | tr -d '\r')
    (cd "$root" && cargo build --locked --release --target-dir target --target "$host")
    exec "$root/target/$host/release/halo$suffix" "$@"
fi

fail "Missing or non-executable Halo binary for $system $machine (${targets[*]}). Keep the bin directory beside the launcher."
