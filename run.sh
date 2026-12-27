#!/bin/sh
cd "$(dirname "$0")" || exit 1
# Homebrew's own Rust has no RISC-V target, so put rustup's cargo first.
export PATH="$(brew --prefix rustup)/bin:$PATH"
./disk.sh disk.img && ./build-img.sh target/2tinyos.img && exec ./qemu.sh target/2tinyos.img
