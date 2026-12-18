#!/bin/sh
# Embedded by apelink -S. Continue into the standard APE loader on x64
# and Arm64. On smaller Linux machines start the bundled native build here.
case "$(uname -m)" in
    i686) halo_cpu=i686 ;;
    armv6l) halo_cpu=arm ;;
    armv7l|armv8l) halo_cpu=armv7 ;;
    riscv64) halo_cpu=riscv64gc ;;
    *) halo_cpu= ;;
esac
if [ -n "$halo_cpu" ]; then
    case "${ANDROID_ROOT:-}/$halo_cpu" in
        /system/armv7) halo_target=armv7-linux-androideabi ;;
        /system/i686) halo_target=i686-linux-android ;;
        */arm|*/armv7) halo_target=$halo_cpu-unknown-linux-musleabihf ;;
        *) halo_target=$halo_cpu-unknown-linux-musl ;;
    esac
    HALO_LAUNCHER=$(command -v "$0") || HALO_LAUNCHER=$0
    export HALO_LAUNCHER
    scratch=$(mktemp -d "${TMPDIR:-/tmp}/.halo-stage-XXXXXX") || exit 1
    trap 'rm -f "$scratch/halo" && rmdir "$scratch"' EXIT
    member="halo-universal/bin/halo-$halo_target"
    if command -v unzip >/dev/null 2>&1; then
        unzip -p "$HALO_LAUNCHER" "$member" > "$scratch/halo" || exit 1
    elif command -v python3 >/dev/null 2>&1; then
        python3 -I -c 'import sys, zipfile
sys.stdout.buffer.write(zipfile.ZipFile(sys.argv[1]).read(sys.argv[2]))' \
            "$HALO_LAUNCHER" "$member" > "$scratch/halo" || exit 1
    else
        echo "Halo needs unzip or Python 3 to start on $halo_cpu." >&2
        exit 1
    fi
    chmod 700 "$scratch/halo" || exit 1
    "$scratch/halo" "$@"
    exit $?
fi
