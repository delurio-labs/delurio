#!/usr/bin/env bash
# Times a cold build of the desktop and samples its memory, on Linux with systemd: the bar is 6 GB and 15 minutes on a
# 32-thread laptop. It builds into a folder of its own and removes it; the toolchain and the crates come first, untimed.
#   ci/cold-build.sh [cargo build's own arguments]
# The memory is the anonymous memory of cargo, rustc and the linker together. The page cache of the files they write is
# left out: the kernel gives it back when another program asks.
set -euo pipefail
cd "$(dirname "$0")/.."

rustup toolchain install >&2
cargo fetch --locked >&2

target=$(mktemp -d "${TMPDIR:-/var/tmp}/delurio-desktop-cold.XXXXXX")
unit=delurio-desktop-cold-$$
trap 'systemctl --user stop "$unit.scope" 2>/dev/null || true; rm -rf "$target"' EXIT

started=$(date +%s)
CARGO_TARGET_DIR=$target systemd-run --user --scope --quiet --unit="$unit" -- \
  cargo build --workspace --locked --offline "$@" >&2 &
build=$!

peak=0
while kill -0 "$build" 2>/dev/null; do
  group=$(systemctl --user show --property=ControlGroup --value "$unit.scope" 2>/dev/null || true)
  if [ -n "$group" ]; then
    now=$(awk '/^anon /{print $2}' "/sys/fs/cgroup$group/memory.stat" 2>/dev/null || true)
    [ "${now:-0}" -gt "$peak" ] && peak=$now
  fi
  sleep 0.5
done
code=0
wait "$build" || code=$?
wall=$(($(date +%s) - started))

echo "cold build: exit $code, $((wall / 60)) min $((wall % 60)) s, anonymous peak $((peak / 1048576)) MiB," \
  "$(nproc) threads, load $(cut -d' ' -f1 /proc/loadavg), $(git rev-parse --short HEAD)"
exit "$code"
