#!/bin/sh
# Usage: build-img.sh OUTPUT [extra cargo args...]
# Builds the kernel, compresses it, and wraps it in the self-extracting boot stub.
set -e
cd "$(dirname "$0")"
! command -v brew >/dev/null || export PATH="$(brew --prefix rustup)/bin:$PATH"
out=$1
shift
cargo build --release "$@" >&2
K=target/riscv64gc-unknown-none-elf/release/os
rustc -O --edition 2024 tools/squash.rs -o target/squash >&2
target/squash "$K" boot/payload.bin >&2
rustc --edition 2024 --target riscv64gc-unknown-none-elf -Cpanic=abort \
    -Clink-arg=-Tboot/stub.ld -Clink-arg=--oformat=binary -o "$out" boot/stub.rs >&2
