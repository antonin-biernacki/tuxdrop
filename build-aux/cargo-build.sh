#!/bin/sh
# Builds one binary of the Cargo workspace and copies it where Meson expects it.
# Usage: cargo-build.sh <cargo> <manifest> <target-dir> <profile> <binary> <output> <localedir>
set -eu

cargo=$1
manifest=$2
target_dir=$3
profile=$4
binary=$5
output=$6
# Where the translations are, built into the binaries (common/build.rs).
export TUXDROP_LOCALEDIR="$7"

if [ "$profile" = release ]; then
    "$cargo" build --manifest-path "$manifest" --target-dir "$target_dir" --release --bin "$binary"
else
    "$cargo" build --manifest-path "$manifest" --target-dir "$target_dir" --bin "$binary"
fi

cp "$target_dir/$profile/$binary" "$output"
