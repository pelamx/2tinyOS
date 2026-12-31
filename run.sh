#!/bin/sh
cd "$(dirname "$0")" || exit 1
# Homebrew's own Rust has no RISC-V target, so put rustup's cargo first.
! command -v brew >/dev/null || export PATH="$(brew --prefix rustup)/bin:$PATH"
# Changing the disk under a running system would damage it.
if lsof disk.img >/dev/null 2>&1; then
    echo "disk.img kullanımda: önce çalışan sistemde shutdown yaz." >&2
    exit 1
fi
./disk.sh disk.img && ./build-img.sh target/2tinyos.img && exec ./qemu.sh target/2tinyos.img
