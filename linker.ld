ENTRY(_start)

SECTIONS
{
    /* OpenSBI jumps to boot/stub.rs at 0x80200000, which unpacks the kernel to here. */
    . = 0x80204000;

    /* Each part starts on its own page, because each gets different permissions (mem.rs). */
    __text_start = .;
    .text : { *(.text.boot) *(.text .text.*) }

    . = ALIGN(4K);
    __rodata_start = .;
    .rodata : { *(.rodata .rodata.* .srodata .srodata.*) }

    . = ALIGN(4K);
    __data_start = .;
    .data : { *(.data .data.* .sdata .sdata.* .got .got.*) }

    .bss (NOLOAD) : ALIGN(8) {
        __bss_start = .;
        *(.bss .bss.* .sbss .sbss.*)
        . = ALIGN(8);
        __bss_end = .;

        . = ALIGN(4K);
        __stack_guard = .;
        . += 4K;
        __stack_bottom = .;
        . += 16K;
        __stack_top = .;
        . += 16K;
        __trap_stack_top = .;
        __kernel_end = .;
    }

    /DISCARD/ : { *(.eh_frame .eh_frame.* .comment .riscv.attributes) }
}
