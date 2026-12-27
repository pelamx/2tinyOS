#!/bin/sh
# Usage: build-img.sh OUTPUT [extra cargo args...]
# Builds the kernel, compresses it, and wraps it in the self-extracting boot stub.
set -e
cd "$(dirname "$0")"
export PATH="$(brew --prefix rustup)/bin:$PATH"
out=$1
shift
cargo build --release "$@" >&2
K=target/riscv64gc-unknown-none-elf/release/os
rustc -O --edition 2021 tools/squash.rs -o target/squash >&2
target/squash "$K" boot/payload.bin >&2
rustc --target riscv64gc-unknown-none-elf -O -Copt-level=z -Clto -Ccodegen-units=1 -Cpanic=abort \
    -Cllvm-args=-inline-threshold=20 \
    -Clink-arg=-Tboot/stub.ld -Clink-arg=--nmagic -Clink-arg=--icf=all \
    -Clink-arg=-znosectionheader -Clink-arg=-znognustack -Cstrip=symbols \
    -o "$out" boot/stub.rs >&2
