#!/bin/sh
# Regenerates rust/xone-gip/include/xone_gip.h from the Rust sources.
#   rust/gen-header.sh           write the header
#   rust/gen-header.sh --check   fail if the committed header is out of date
set -eu
crate="$(cd "$(dirname "$0")/xone-gip" && pwd)"
out="$crate/include/xone_gip.h"

if [ "${1:-}" = "--check" ]; then
	tmp="$(mktemp)"
	trap 'rm -f "$tmp"' EXIT
	cbindgen --quiet --config "$crate/cbindgen.toml" --output "$tmp" "$crate"
	if ! cmp -s "$tmp" "$out"; then
		echo "$out is out of date; run rust/gen-header.sh" >&2
		diff -u "$out" "$tmp" >&2 || true
		exit 1
	fi
	exit 0
fi

cbindgen --quiet --config "$crate/cbindgen.toml" --output "$out" "$crate"
