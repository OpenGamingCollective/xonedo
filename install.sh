#! /usr/bin/env bash

set -eu

if [ "$(id -u)" -ne 0 ]; then
    echo 'This script must be run as root!' >&2
    exit 1
fi

if ! [ -x "$(command -v dkms)" ]; then
    echo 'This script requires DKMS!' >&2
    exit 1
fi

if [ -f /usr/local/bin/xow ]; then
    echo 'Please uninstall xow!' >&2
    exit 1
fi

if [ -n "${SUDO_USER:-}" ]; then
    # Run as normal user to prevent "unsafe repository" error
    version=$(sudo -u "$SUDO_USER" git describe --tags 2> /dev/null || echo unknown)
else
    version=unknown
fi

# remove "v" prefix
version=${version##v}

# The GIP protocol core is Rust (rust/xone-gip). DKMS builds as root while
# rustup installs per user, so find the real rustc binary of whoever ran sudo
# (not the rustup proxy, which only works for its owner) and hand its path to
# the build. XONE_RUSTC=/path/to/rustc overrides the search.
find_rustc() {
    local sysroot=''

    if [ -n "${SUDO_USER:-}" ]; then
        sysroot=$(sudo -u "$SUDO_USER" -H sh -c \
            '[ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"; rustc --print sysroot' \
            2> /dev/null) || true
    fi

    if [ -z "$sysroot" ]; then
        sysroot=$(rustc --print sysroot 2> /dev/null) || true
    fi

    if [ -n "$sysroot" ] && [ -x "$sysroot/bin/rustc" ]; then
        echo "$sysroot/bin/rustc"
    fi
}

rustc_path=${XONE_RUSTC:-$(find_rustc)}
if [ -z "$rustc_path" ]; then
    echo 'xone needs Rust to build. Install it from https://rustup.rs, then run:' >&2
    echo '  rustup target add x86_64-unknown-none' >&2
    exit 1
fi

if ! [ -d "$("$rustc_path" --print sysroot)/lib/rustlib/x86_64-unknown-none" ]; then
    echo "The Rust kernel target is missing for $rustc_path. Run:" >&2
    echo '  rustup target add x86_64-unknown-none' >&2
    exit 1
fi

source="/usr/src/xone-$version"
log="/var/lib/dkms/xone/$version/build/make.log"

if [ -n "$(dkms status xone)" ]; then
    echo -e 'Driver is already installed, uninstalling...\n'
    ./uninstall.sh --no-firmware
fi

echo "Installing xone $version..."
cp -r . "$source"
# Rust build output from development (cargo, fuzzers) is not needed
rm -rf "$source/rust/target" "$source/rust/xone-gip/fuzz/target" "$source/tests/fuzz/rust-target"
find "$source" -type f \( -name dkms.conf -o -name '*.c' \) -exec sed -i "s/#VERSION#/$version/" {} +

# The MAKE line passes the rustc found above. Kernels built using clang
# (i.e. "clang" is in the kernel version string) also need LLVM=1.
llvm=''
if [ -n "$(cat /proc/version | grep clang)" ]; then
    llvm='V=1 LLVM=1 '
fi
echo 'MAKE[0]="make '"$llvm"'-C ${kernel_source_dir}'\
    'M=${dkms_tree}/${PACKAGE_NAME}/${PACKAGE_VERSION}/build'\
    "XONE_RUSTC=$rustc_path\"" \
    >> "$source/dkms.conf"

if [ "${1:-}" == --debug ]; then
    echo 'ccflags-y += -DDEBUG' >> "$source/Kbuild"
fi

if dkms install -m xone -v "$version" --force; then
    # The blacklist should be placed in /usr/local/lib/modprobe.d for kmod 29+
    install -D -m 644 install/modprobe.conf /etc/modprobe.d/xone-blacklist.conf

    # Avoid conflicts between mt76x2u and xone
    if lsmod | grep -q '^mt76x2u'; then
        modprobe -r mt76x2u
    fi
else
    if [ -r "$log" ]; then
        cat "$log" >&2
    fi

    exit 1
fi

echo -e "\nxone installation finished\n"
