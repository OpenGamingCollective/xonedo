#!/usr/bin/env bash
# Fetch amd64 kernel headers for the newest build of a kernel series from
# Ubuntu's mainline archive, unpack them under a directory and print the
# resulting KDIR. Picks the newest point release whose amd64 build succeeded;
# falls back to the newest -rc when the series has no final release yet.
#
#   .github/scripts/mainline-headers.sh 6.12 /tmp/headers   -> /tmp/headers/usr/src/linux-headers-6.12.N-...-generic
set -euo pipefail

series="$1"
dest="$2"
base="https://kernel.ubuntu.com/mainline"

fetch() { curl -fsSL --retry 4 --retry-delay 5 "$@"; }

index="$(fetch "$base/")"
# vX.Y, vX.Y.Z (final) first, newest first; then vX.Y-rcN, newest first.
finals="$(grep -oE "href=\"v${series//./\\.}(\.[0-9]+)?/\"" <<<"$index" | sed -E 's/href="(.*)\/"/\1/' | sort -Vr || true)"
rcs="$(grep -oE "href=\"v${series//./\\.}-rc[0-9]+/\"" <<<"$index" | sed -E 's/href="(.*)\/"/\1/' | sort -Vr || true)"

for tag in $finals $rcs; do
	listing="$(fetch "$base/$tag/" || true)"
	debs="$(grep -oE 'href="amd64/linux-headers-[^"]*(_all|-generic_[^"]*_amd64)\.deb"' <<<"$listing" | sed -E 's/href="(.*)"/\1/' || true)"
	if [ "$(wc -w <<<"$debs")" -ne 2 ]; then
		echo "$tag: no amd64 headers (build failed upstream), trying older" >&2
		continue
	fi
	echo "Using $tag" >&2
	mkdir -p "$dest"
	for deb in $debs; do
		fetch -o "$dest/$(basename "$deb")" "$base/$tag/$deb"
		dpkg-deb -x "$dest/$(basename "$deb")" "$dest"
		rm "$dest/$(basename "$deb")"
	done
	ls -d "$dest"/usr/src/linux-headers-*-generic
	exit 0
done

echo "No usable amd64 headers found for $series" >&2
exit 1
