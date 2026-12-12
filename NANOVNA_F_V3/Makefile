# DipStick for the NanoVNA-F V3 (Artery AT32F403A, 1 MHz - 4 GHz). Bare metal: needs only arm-none-eabi-gcc.
#   make            -> build/NanoVNA-FV3_DipStick-$(VERSION).bin
# The program, the board support and the fonts are the F V2 port's own files (../NANOVNA_F_V2),
# built with -DDT_FV3; this folder adds the F V3's signal source and receiver (rf.c) and its
# screen register tables (panels.h).
# To install: rename the file to update.bin, power on holding the middle key, copy it to the drive
# that appears, power off and on. (The unit's bootloader only looks for a file called update.bin.)
CC      = arm-none-eabi-gcc
OBJCOPY = arm-none-eabi-objcopy
SIZE    = arm-none-eabi-size
V2      = ../NANOVNA_F_V2
DEFS    = -DDT_V2 -DDT_FV2 -DDT_FV3 -DDT_SCALE2=3
CFLAGS  = -mcpu=cortex-m3 -mthumb -O2 -ffunction-sections -fdata-sections -fno-strict-aliasing \
          -Wall -Wextra -Wno-unused-parameter -Wno-unused-function -Wno-unused-variable -std=gnu11 $(DEFS) -I. -I$(V2) -I.. -I../vna_modules
LDFLAGS = -T $(V2)/link.ld -nostartfiles -Wl,--gc-sections -specs=nano.specs -specs=nosys.specs
SRCS    = $(V2)/dipstick.c $(V2)/hw.c rf.c $(V2)/startup.c $(V2)/dt_fonts_x15.c ../vna_modules/dt_screens.c ../vna_modules/dt_gfx.c
VERSION = V0.2
OUT     = build/NanoVNA-FV3_DipStick-$(VERSION)

all: $(OUT).bin
$(OUT).elf: $(SRCS) $(V2)/hw.h $(V2)/rf.h panels.h $(V2)/link.ld ../vna_modules/dt_ui.c ../vna_modules/dt_analyzer.c
	@mkdir -p build
	$(CC) $(CFLAGS) $(LDFLAGS) -o $@ $(SRCS) -lm
$(OUT).bin: $(OUT).elf
	$(OBJCOPY) -O binary $< $@
	$(SIZE) $<
clean:
	rm -rf build
