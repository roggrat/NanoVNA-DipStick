/* NanoVNA-F V3 (Artery processor; the stock image shows at least 512 KB flash and more than 96 KB RAM).
 * The size of the flash is not known, so nothing above the first 512 KB is used:
 *   0x08000000  64 KB   the U-disk bootloader (never touched)
 *   0x08010000  176 KB  the application (this image)
 *   0x0803C000  46 KB   DipStick's settings and calibrations (FLASH2_BASE in hw.h)
 * The stock firmware's image covers all of this, so going back to stock replaces it.
 */
MEMORY {
  FLASH (rx)  : ORIGIN = 0x08010000, LENGTH = 176K
  RAM   (rwx) : ORIGIN = 0x20000000, LENGTH = 96K
}
_estack = ORIGIN(RAM) + LENGTH(RAM);
SECTIONS {
  .isr_vector : { KEEP(*(.isr_vector)) } > FLASH
  .text : { *(.text*) *(.rodata*) . = ALIGN(4); } > FLASH
  _sidata = LOADADDR(.data);
  .data : { _sdata = .; *(.data*) . = ALIGN(4); _edata = .; } > RAM AT > FLASH
  .bss  : { _sbss = .; *(.bss*) *(COMMON) . = ALIGN(4); _ebss = .; } > RAM
}
