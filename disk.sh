#!/bin/sh
# Usage: disk.sh IMAGE. Compiles the programs in user/ and puts them on the disk image.
set -e
cd "$(dirname "$0")"
rm -rf target/user
mkdir -p target/user
rustc --edition=2024 -o target/mkdisk tools/mkdisk.rs
for source in user/*.rs; do
    name=$(basename "$source" .rs)
    [ "$name" != sys ] || continue # shared code, not a program
    # Whoever guesses passwords uses the fastest code, so these need it too.
    case $name in adduser | login | passwd | su) level=3 ;; *) level=z ;; esac
    rustc --edition=2024 -Copt-level=$level -Clto -Ccodegen-units=1 -Cpanic=abort -Cstrip=symbols -Clink-arg=-Tuser/user.ld -Clink-arg=--nmagic \
        --target riscv64gc-unknown-none-elf -o "target/user/$name" "$source"
done
# web and apt are the only programs with libraries: Cargo.lock pins their exact versions and checksums.
RUSTFLAGS='-Clink-arg=-T../user/user.ld -Clink-arg=--nmagic' cargo build -q --release --locked \
    --manifest-path web/Cargo.toml --target riscv64gc-unknown-none-elf --target-dir target/web
cp target/web/riscv64gc-unknown-none-elf/release/web target/web/riscv64gc-unknown-none-elf/release/apt target/user/
target/mkdisk "$1" target/user/*
