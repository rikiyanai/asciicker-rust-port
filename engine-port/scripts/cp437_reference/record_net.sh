#!/usr/bin/env bash
# Records the reference data in tests/golden/net with the C++ CP437 runtime.
#
# Usage: record_net.sh RUNTIME_DIR
#   RUNTIME_DIR  checkout of https://github.com/rikiyanai/AsciickerY92-CP437-runtime,
#                recorded so far from commit 9d4048936edffb1facb9cdfb33e20f1e452f21ba
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
golden=$(cd "$here/../../tests/golden" && pwd)/net
scratch=$(mktemp -d)
trap 'rm -rf -- "$scratch"' EXIT

record() { # NAME DIRECTORY [FLAG...]
  local name=$1 directory=$2
  shift 2
  mkdir -p "$golden/$name"
  # Only the functions that are used must link; the rest of these files is dropped.
  (cd "$directory" && g++ -std=gnu++17 -O2 -w -DGAME -DPURE_TERM -D_USE_MATH_DEFINES "$@" \
    -ffunction-sections -fdata-sections -Wl,--gc-sections \
    -I. -Iengine -Iengine/render -Ieditor -Iplatform -Iserver \
    engine/snapshot_client/{local,remote}_snapshot_presentation_track.cpp \
    engine/snapshot_client/snapshot_stream_applier.cpp server/mp_move.cpp \
    "$here/record_net.cpp" -o "$scratch/record_$name")
  "$scratch/record_$name" "$golden/$name"
}

runtime=$(cd "$1" && pwd)
record root "$runtime"
record numabe "$runtime/numabe" -DNUMABE
# Input and smoothing are the same in both.
cmp "$golden/root/input.txt" "$golden/numabe/input.txt"
cmp "$golden/root/smoothing.txt" "$golden/numabe/smoothing.txt"
rm "$golden/numabe/input.txt" "$golden/numabe/smoothing.txt"
