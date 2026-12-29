ENTRY(_start)
kernel = 0x80204000;
SECTIONS
{
    . = 0x80200000;
    .text : { KEEP(*(.text.boot)) }
    /* The stub clears memory from just below BASE (0x80204000). */
    ASSERT(. <= 0x80203fe0, "boot image too big")
    /DISCARD/ : { *(.text .text.* .riscv.attributes .eh_frame*) }
}
