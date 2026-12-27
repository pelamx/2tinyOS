ENTRY(_start)
kernel = 0x80202000;
SECTIONS
{
    . = 0x80200000;
    .text : { KEEP(*(.text.boot)) }
    /* The stub clears memory from just below BASE (0x80202000). */
    ASSERT(. <= 0x80201fe0, "boot image too big")
    /DISCARD/ : { *(.text .text.* .riscv.attributes .eh_frame*) }
}
