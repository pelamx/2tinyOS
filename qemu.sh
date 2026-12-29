#!/bin/sh
# Usage: qemu.sh KERNEL. Cargo calls this for "cargo run"; DISK chooses another disk image,
# CORES the number of processor cores and MEMORY the size of the RAM.
# The network reaches outside through QEMU, but nothing outside can open a connection to the system.
exec qemu-system-riscv64 -machine virt -smp "${CORES:-$(getconf _NPROCESSORS_ONLN)}" -m "${MEMORY:-1G}" -rtc base=localtime -nographic -kernel "$1" \
    -global virtio-mmio.force-legacy=false \
    -drive "file=${DISK:-disk.img},if=none,format=raw,id=disk" -device virtio-blk-device,drive=disk \
    -netdev user,id=net -device virtio-net-device,netdev=net \
    -device virtio-rng-device
