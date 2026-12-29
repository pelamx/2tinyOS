ENTRY(_start)
kernel = 0x80203000;
SECTIONS
{
    . = 0x80200000;
    .text : { KEEP(*(.text.boot)) }
    /* The stub clears memory from just below BASE (0x80203000). */
    ASSERT(. <= 0x80202fe0, "boot image too big")
    /DISCARD/ : { *(.text .text.* .riscv.attributes .eh_frame*) }
}
