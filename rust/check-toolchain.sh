#!/bin/sh
# Called by Kbuild before compiling xone-gip. Rust is required (no C
# fallback), so stop early with instructions instead of a rustc error.
#   check-toolchain.sh <rustc> <target>
set -eu
rustc="$1"
target="$2"

if ! command -v "$rustc" >/dev/null 2>&1; then
	cat >&2 <<MSG
xone: Rust compiler '$rustc' not found. xone needs Rust to build.
  Install it (https://rustup.rs), then: rustup target add $target
  If rustc is installed for another user (DKMS builds run as root), pass its
  path: make XONE_RUSTC=/home/<user>/.cargo/bin/rustc
MSG
	exit 1
fi

sysroot="$("$rustc" --print sysroot)"
if [ ! -d "$sysroot/lib/rustlib/$target" ]; then
	cat >&2 <<MSG
xone: the Rust standard library for '$target' is missing.
  Run: rustup target add $target
MSG
	exit 1
fi
