#!/bin/sh
# Called by Kbuild after compiling xone-gip. The object may only reference
# symbols the kernel provides on purpose. Anything else (most likely a
# core::panicking function, i.e. a panic path the code failed to avoid)
# fails the build.
#   check-symbols.sh <nm> <object>
set -eu
nm="$1"
obj="$2"

bad="$("$nm" -u "$obj" | awk '{ print $2 }' | grep -vxE \
	'__x86_return_thunk|__x86_indirect_thunk_[a-z0-9]+|__x86_indirect_call_thunk_[a-z0-9]+|memcpy|memmove|memset|memcmp|bcmp' \
	|| true)"

if [ -n "$bad" ]; then
	echo "xone: $obj references symbols outside the allowlist:" >&2
	echo "$bad" | sed 's/^/  /' >&2
	echo "Demangled:" >&2
	"$nm" -uC "$obj" | sed 's/^ *U /  /' >&2
	echo "  core::panicking::* means a code path can panic; make it return an error instead." >&2
	exit 1
fi
