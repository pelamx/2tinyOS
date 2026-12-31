#!/bin/sh
# Compiles the programs in packages/src/ and lists them in packages/index.txt, where apt finds them.
# After a change, commit the results too: apt downloads them from the main branch on GitHub.
set -e
cd "$(dirname "$0")"
! command -v brew >/dev/null || export PATH="$(brew --prefix rustup)/bin:$PATH"
for source in packages/src/*.rs; do
    name=$(basename "$source" .rs)
    rustc --edition=2024 -Copt-level=z -Clto -Ccodegen-units=1 -Cpanic=abort -Cstrip=symbols -Clink-arg=-Tuser/user.ld -Clink-arg=--nmagic \
        --target riscv64gc-unknown-none-elf --crate-name "package_$(echo "$name" | tr - _)" -o "packages/$name" "$source"
    echo "$name $(($(wc -c <"packages/$name"))) $(shasum -a 256 "packages/$name" | cut -d ' ' -f 1) $(sed -n 's|^// about: ||p' "$source")"
done >target/index.txt
mv target/index.txt packages/index.txt
