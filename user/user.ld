ENTRY(_start)

SECTIONS
{
    . = 0x10000;
    .text : { *(.text .text.*) }
    . = ALIGN(4K);
    .rodata : { *(.rodata .rodata.* .srodata .srodata.*) }
    . = ALIGN(4K);
    .data : { *(.data .data.* .sdata .sdata.* .got .got.*) }
    .bss : { *(.bss .bss.* .sbss .sbss.*) }
    /DISCARD/ : { *(.eh_frame .eh_frame.* .comment .riscv.attributes) }
}
