ENTRY(_start)

SECTIONS
{
    . = 0x2000010000; /* the kernel gives programs the part from 0x2000000000 on */
    .text : { *(.text .text.*) }
    . = ALIGN(4K);
    .rodata : { *(.rodata .rodata.* .srodata .srodata.*) }
    . = ALIGN(4K);
    .data : { *(.data .data.* .sdata .sdata.* .got .got.*) }
    .bss : { *(.bss .bss.* .sbss .sbss.*) }
    /DISCARD/ : { *(.eh_frame .eh_frame.* .comment .riscv.attributes) }
}
