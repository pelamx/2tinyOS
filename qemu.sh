#!/bin/sh
# Usage: qemu.sh KERNEL. Cargo calls this for "cargo run"; DISK chooses another disk image.
exec qemu-system-riscv64 -machine virt -m 8M -nographic -kernel "$1" \
    -global virtio-mmio.force-legacy=false \
    -drive "file=${DISK:-disk.img},if=none,format=raw,id=disk" -device virtio-blk-device,drive=disk
