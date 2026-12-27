ENTRY(_start)
SECTIONS {
  /* Linked and run high, so decompressing to 0x80200000 does not touch this code. */
  . = 0x80300000;
  .text : { *(.text.boot) *(.text .text.*) }
  .rodata : { *(.rodata .rodata.* .srodata .srodata.*) }
  .data : { *(.data .data.* .sdata .sdata.*) }
  .bss (NOLOAD) : ALIGN(8) {
    __bss_start = .;
    *(.bss .bss.* .sbss .sbss.*)
    . = ALIGN(8);
    __bss_end = .;
    . = ALIGN(16); . += 16K; __stack_top = .;
  }
  /DISCARD/ : { *(.eh_frame .eh_frame.* .comment .riscv.attributes) }
}
