#!/usr/bin/env bash
# Run only on a fresh GitHub runner. Always address the emulator we start.
set -euo pipefail
work="$RUNNER_TEMP/release"
app="$work/Halo.exe"
tools="${ANDROID_NDK_HOME:-$ANDROID_NDK_ROOT}/toolchains/llvm/prebuilt/linux-x86_64/bin"
export PATH="$ANDROID_HOME/platform-tools:$ANDROID_HOME/cmdline-tools/latest/bin:$PATH"

chmod u+x "$app"
version=$(sh "$app" --version)
test "$version" = "halo ${HALO_TAG#v}"
python3 -I -c 'import sys, zipfile
sys.stdout.buffer.write(zipfile.ZipFile(sys.argv[1]).read("halo-universal/bin/halo-x86_64-linux-android"))' \
  "$app" > "$work/halo"
"$tools/llvm-readelf" -l "$work/halo" | grep -F '/system/bin/linker64'
"$tools/x86_64-linux-android24-clang" -std=c17 hello-world/main.c -o "$work/hello"
python3 -B scripts/handoff.py save "$app" "$work/history"
doc="$work/history/sample.halo"
sh "$app" --history "$doc" > "$work/expected"
head -c 12 "$doc" > "$work/broken.halo"

image='system-images;android-34;default;x86_64'
export ANDROID_USER_HOME="$RUNNER_TEMP/halo-android"
export ANDROID_EMULATOR_HOME="$ANDROID_USER_HOME"
export ANDROID_AVD_HOME="$ANDROID_USER_HOME/avd"
mkdir -p "$ANDROID_AVD_HOME"
sdkmanager --install emulator "$image" </dev/null
echo no | avdmanager create avd --name halo --package "$image"
avdmanager list avd
emulator="$ANDROID_HOME/emulator/emulator"
"$emulator" -list-avds | grep -Fx halo
if [[ ! -w /dev/kvm ]]; then
  sudo setfacl -m "u:$(id -un):rw" /dev/kvm
fi
adb start-server
"$emulator" -avd halo -port 5554 -accel on \
  -no-snapshot -no-window -no-audio -no-boot-anim -gpu swiftshader_indirect \
  > "$RUNNER_TEMP/emulator.log" 2>&1 &
pid=$!
trap 'kill "$pid" 2>/dev/null || true' EXIT
device() { timeout 40 adb -s emulator-5554 "$@"; }
for _ in {1..90}; do
  if ! kill -0 "$pid" 2>/dev/null; then
    tail -40 "$RUNNER_TEMP/emulator.log"
    exit 1
  fi
  if [[ $(timeout 5 adb -s emulator-5554 shell getprop sys.boot_completed 2>/dev/null) == 1 ]]; then
    break
  fi
  sleep 2
done
if [[ $(device shell getprop sys.boot_completed) != 1 ]]; then
  tail -40 "$RUNNER_TEMP/emulator.log"
  exit 1
fi
test "$(device shell getprop ro.kernel.qemu)" = 1
test "$(device shell getprop ro.product.cpu.abi)" = x86_64
test "$(device shell getprop ro.build.version.sdk)" = 34
echo "Running $HALO_TAG in the Android API 34 x86-64 emulator"

root=/data/local/tmp/halo-check
device shell "mkdir $root && mkdir $root/sample"
device push "$work/halo" "$doc" "$work/broken.halo" "$root/"
device push hello-world/main.c "$work/hello" "$root/sample/"
device shell "chmod 700 $root/halo $root/sample/hello"
remote() { device shell "cd $root && export HOME=$root TMPDIR=$root && $1"; }
android_version=$(remote './halo --version')
test "$android_version" = "$version"
remote "./halo --core --once --query 'kind=file head' sample" | grep -F main.c
output=$(remote './halo --once sample --exec ./hello')
test "$output" = 'Hello World ! 1+ 1 = 2'
echo "$output"
remote './halo --history sample.halo' | cmp - "$work/expected"
for rev in 1 2 3; do
  sh "$app" --restore "$doc" "$work/host-$rev" "$rev"
  remote "./halo --restore sample.halo copy-$rev $rev"
  remote "cat copy-$rev/main.py" | cmp - "$work/host-$rev/main.py"
  remote "test ! -e copy-$rev/.env && test ! -e copy-$rev/.codex-attachments"
  echo "Revision $rev matches the Linux restore"
done
if remote './halo --restore broken.halo refused' > "$work/rejection" 2>&1; then
  echo 'A truncated document unexpectedly restored'
  exit 1
fi
grep -F 'incomplete .halo' "$work/rejection"
remote 'test ! -e refused'
{
  echo "### Halo $HALO_TAG on the Android API 34 x86-64 emulator"
  echo "Package SHA-256 · \`$(sha256sum "$app" | cut -d' ' -f1)\`"
  echo
  echo "The extracted native executable inspected C source and launched an NDK-built program from adb shell."
  echo "Restored main.py matched Linux byte for byte in all three revisions. The incomplete copy was refused."
  echo "Physical devices, Termux, on-device compilation and other ABIs remain untested here."
} >> "$GITHUB_STEP_SUMMARY"
