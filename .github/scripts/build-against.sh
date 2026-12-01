#!/usr/bin/env bash
# Build the modules against the newest Ubuntu mainline headers of one kernel
# series, using the same GCC major version the kernel was built with: the
# host's gcc-N when installed, otherwise the official gcc:N container (newer
# mainline kernels use a newer GCC than the CI runner ships).
#
#   .github/scripts/build-against.sh 6.12 [headers-dir]
# Needs curl, dpkg-deb, rustc with the x86_64-unknown-none target, and gcc-N or docker. Warnings are errors (-Werror) so a new
# kernel API change can't slip through as a warning.
set -euo pipefail

series="$1"
headers="${2:-$(mktemp -d)}"
src="$(cd "$(dirname "$0")/../.." && pwd)"

kdir="$("$src/.github/scripts/mainline-headers.sh" "$series" "$headers")"
cc_text="$(sed -n 's/^CONFIG_CC_VERSION_TEXT="\(.*\)"/\1/p' "$kdir/.config")"
gcc_major="$(grep -oE 'gcc-[0-9]+' <<<"$cc_text" | head -n1 | cut -d- -f2)"
echo "Kernel $(basename "$kdir"), built with: $cc_text -> gcc:$gcc_major"

name="$(basename "$kdir")"
make_args=(M=/src ccflags-y=-Werror -j"$(nproc)" modules)

# Prefer the host's gcc-N (Ubuntu 24.04 has 13 and 14). Mainline headers'
# host tools need glibc >= 2.38, which the Debian gcc:13/14 images lack.
if command -v "gcc-$gcc_major" >/dev/null; then
	make -C "$kdir" M="$src" CC="gcc-$gcc_major" ccflags-y=-Werror -j"$(nproc)" modules
	ls -1 "$src"/*.ko
	exit 0
fi

# The image has no Rust: lend it the host's toolchain (rustc and its
# x86_64-unknown-none standard library) read-only.
rust_sysroot="$(rustc --print sysroot)"

docker run --rm \
	-v "$headers/usr/src:/usr/src:ro" \
	-v "$src:/src" -w /src \
	-v "$rust_sysroot:/rust:ro" \
	"gcc:$gcc_major" \
	sh -c 'make -C "/usr/src/$0" CC=gcc XONE_RUSTC=/rust/bin/rustc "$@" && ls -1 /src/*.ko' "$name" "${make_args[@]}"
