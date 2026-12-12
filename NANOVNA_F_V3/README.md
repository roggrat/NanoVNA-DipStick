# DipStick for the NanoVNA-F V3 (experimental)

DipStick as its own firmware for SYSJOINT's **NanoVNA-F V3** (4.3" touch screen,
1 MHz to 6.3 GHz). It is the [NanoVNA-F V2 port](../NANOVNA_F_V2/) with the F V3's
own signal source, receiver and screen start-up: the program, the board support
and the fonts are the F V2 port's files, built with `-DDT_FV3`; this folder adds
`rf.c` and `panels.h`.

**Status: runs on one Rev.B unit, where it passes its board check and gives a
believable SWR reading on PORT 1; its accuracy has not been measured.** The F V3 is undocumented, so the hardware was worked out
by running SYSJOINT's stock firmware (v0.6.0) instruction by instruction on a PC
and recording what it sends to each chip. This port was then run the same way
and its output compared (see "How it was checked"). On a Rev.B unit with a
`00 80 00` screen (table F) the bootloader takes the image, the screen and
backlight come up, both Si5351s answer, and the reference and PORT 1 paths carry
signal at 10, 145 and 1000 MHz with PORT 2 60 to 75 dB below them. Rev.D
(LMX2572) and the other five panels have only been run in the emulator. Treat
the first install as a test, and keep the stock firmware file at hand.

Covers both board versions the stock firmware knows about, told apart by the
same strap it uses: **Rev.B** (two MAX2870/2871 synthesizers) and **Rev.D** (two
LMX2572). And all six LCD panels it has register settings for.

Frequency range here: **1 MHz to 4 GHz**. The hardware goes on to 6.3 GHz, but
DipStick keeps frequencies in 32 bits, which stops just above 4 GHz.

Not yet: brightness control (the backlight is full on), the buzzer, USB, PORT 2
(S21), turning the screen over.

## Installing, and going back

Exactly as on the F V2. The unit's built-in updater is never touched, so you can
always go back.

**Before you start:** have SYSJOINT's stock firmware for the F V3 (`update.bin`
from their `NanoVNA-F_V3_App` download) somewhere safe. That file is your way back.
Your stock calibrations and settings live on the unit's own drive, which
DipStick does not write to.

1. **Rename** `NanoVNA-FV3_DipStick-Vx.x.bin` to `update.bin`.
2. Switch the unit **off**. **Hold the middle key** and switch it on, with the
   USB cable plugged into the computer. A small drive appears.
3. **Copy `update.bin` onto that drive**, wait for the copy to finish, give it a
   few more seconds, then eject the drive.
4. Switch the unit **off and on**. DipStick starts, and asks for a touch
   calibration (three crosses) the first time.

**To go back to the stock firmware**, do the same with SYSJOINT's `update.bin`.

### If something is wrong

- **Hold the left or the right key while switching on** for the board check:
  which board version and screen were found, whether both Si5351 chips answer,
  the signal level on the reference, PORT 1 and PORT 2 paths at 10, 145 and
  1000 MHz, and which keys the firmware sees held. It stays up until you press
  the middle key. A photo of that screen is the most useful thing to send with
  a report.
- **Screen dark:** the backlight pin may be wrong for your unit (see the
  open questions below). Go back to stock.
- **Screen lit but scrambled, on a panel that answers `00 80 00`:** hold **both
  side keys** (left and right) while switching on. That changes to the second register table
  for that panel ID and remembers it (the stock firmware does this with a file
  called `lcd.txt` holding `1`). Do it again to change back.
- **Picture upside down:** not adjustable yet; report it.

## Building

Needs only `arm-none-eabi-gcc` (tested with Arm GNU Toolchain 14.2):

    make -C NANOVNA_F_V3

The result is `NANOVNA_F_V3/build/NanoVNA-FV3_DipStick-<version>.bin`.

| File | What it is |
|---|---|
| `rf.c` | Signal source, receiver switching and sampling for the F V3, both board versions |
| `panels.h` | Register settings for the six LCD panels (generated from the stock firmware's start-up sequences) |
| `../NANOVNA_F_V2/dipstick.c`, `hw.c`, `hw.h`, `rf.h`, `startup.c`, `link.ld`, `dt_fonts_x15.c` | Shared with the F V2 port; what differs for the F V3 is marked `DT_FV3` |

## How it was checked

1. **Against the stock firmware, chip by chip.** Both firmwares were run in an
   emulator (Unicorn) with the same decoders watching the pins.
   - Tuning: at 19 frequencies from 1 MHz to 4 GHz, on each board version, every
     value sent to the Si5351 and to both synthesizers is the same as the stock
     firmware's. (The one difference: on coming back to the low band this port
     repeats the Si5351's full switch-on sequence, where the stock firmware
     sends part of it.)
   - Start-up: the same register loads for both Si5351s, the MAX2871s and the
     LMX2572s.
   - Screen: for each of the six panels, the same register stream as the stock
     firmware, except the orientation entry (portrait for DipStick).
2. **By the numbers.** 3,783 frequencies were put through the tuning code on
   each board version and the chips' registers turned back into frequencies. On
   every one the oscillators are inside their ranges and the receiver's first
   mixer signal sits 44.99 MHz above the test signal: exactly on Rev.B and above
   23.5 MHz on Rev.D, within 0.33 Hz below that.
3. **Whole program.** The firmware boots in the emulator on both board versions,
   shows the board check, skips touch calibration on a key press and runs its
   sweep loop with the main menu drawn.
4. **Screens.** The PC simulator tests (`tools/sim/dt_sim.c`) pass built for the
   F V3, as they do for the H4, V2_2 and F V2.

Not checked, because it needs a unit: that the backlight comes on, that the
picture is the right way up, touch, real signal levels, settling times, and
measurement quality.

## What we know about the hardware

Read from the stock firmware v0.6.0 (and a published teardown of a Rev.B unit for
the part numbers). No SYSJOINT code is included here; the LCD register settings
and the synthesizer start-up tables are the values their firmware sends.

| Part | What it is |
|---|---|
| Processor | Artery AT32F403AVGT7, 12 MHz crystal, run at 168 MHz (as the F V2) |
| Screen | 480 x 800, 16-bit parallel bus (FSMC NE1, register select on A16). Six panel types, picked by the ID read with commands `0x0400` to `0x0402` |
| Touch | Resistive, XPT2046 |
| Low-band source | Si5351 "A", below 23.5 MHz: output 1 is the test signal |
| Synthesizers | Rev.B: two MAX2870/2871. Rev.D: two LMX2572. 24 MHz reference. Number 1 is the test signal from 23.5 MHz up; number 2 is the first mixer signal at every frequency, 44.99 MHz above the test signal |
| Receiver | Two conversions: first mixer, 45 MHz crystal filter, second mixer fed with a fixed 44.84 MHz from Si5351 "B" output 0, then 150 kHz to the processor's ADC, sampled at 1.5 MHz (10 samples a cycle) |
| Storage | SPI flash holding the unit's drive (stock settings, calibrations, `lcd.txt`). Not used by DipStick, which keeps its own data in the processor's second flash bank (`0x08080000`) |

| Signal | Pin |
|---|---|
| Keys left / middle / right (pressed = high) | PC9 / PC8 / PC7 |
| LCD data, control | FSMC: PD0, 1, 4, 5, 7, 8, 9, 10, 11, 14, 15 and PE7 to PE15 |
| LCD reset | PD13 |
| Backlight (timer 2 channel 3 in the stock firmware) | PA2 |
| Buzzer (timer 1 channel 3 in the stock firmware) | PA10 |
| Touch SCK / MISO / MOSI / select | PB3 / PB4 / PB5 / PD6 |
| SPI flash select | PE1 |
| Battery, half its voltage (ADC channel 10) | PC0 |
| Receiver output (ADC channel 6) | PA6 |
| Board version strap (low: Rev.B, high: Rev.D) | PC12 |
| Si5351 A I2C SCL / SDA | PB8 / PB9 |
| Si5351 B I2C SCL / SDA | PB0 / PB1 |
| Rev.B synthesizer 1 LE / CLK / DATA | PE2 / PE4 / PE3 |
| Rev.B synthesizer 2 LE / CLK / DATA | PE6 / PE5 / PE3 |
| Rev.D synthesizers SCK / SDI (SPI2) | PB13 / PB15 |
| Rev.D synthesizer 1 / 2 chip select | PE3 / PE2 |
| Source select: Si5351 / synthesizer 1 | PA7 = 0 / 1 |
| Receiver gain, two bits | PC1, PC2 |
| Receiver input: reference / PORT 1 reflection | PC3 = 1 / 0 (PC4, PC5, PA1, PA5 = 0) |
| Receiver input: PORT 2 | PC3 = 0; PC4, PC5, PA1, PA5 = 1 |

Flash layout: bootloader `0x08000000` (64 KB), application `0x08010000` (the
stock v0.6.0 image is 231 KB), second bank `0x08080000` (512 KB), which the stock
firmware does not use.

On Rev.B the MAX2871 oscillators move in 10 kHz steps. The stock firmware
rounds each synthesizer down on its own, which can leave the receiver's signal
a few hundred hertz off 150 kHz. This port instead puts the first mixer signal
on the nearest step and the test signal exactly 44.99 MHz below it, so the
test signal can be up to 5 kHz from the frequency asked for at 3 GHz and above
(40 Hz at 1 MHz), and the receiver always sees exactly 150 kHz.

Open questions:

- **Backlight and buzzer pins.** On the F V2 the backlight is PA10. The F V3's
  stock firmware runs a steady brightness-controlled signal on PA2 and two short
  2.3 kHz bursts on PA10 at start-up, so this port drives PA2 high as the
  backlight and holds PA10 low. Right on the Rev.B unit tried.
- **Which way up the picture is.** It uses the same orientation setting as the
  F V2 port, which is right if the panel is mounted the same way (it is, on the
  table F panel tried).
- **Settling times** after tuning (2 ms on Rev.D, 3 ms on Rev.B, 30 ms on a
  change of band) and after moving the receiver switch (0.3 ms) are estimates.
- PA8 (raised while sweeping), PA9 (pulsed low at start-up), PB12, PC10 and PE0
  are driven as the stock firmware drives them; what they do is unknown.
- Board versions after Rev.D: the stock firmware has names up to Rev.H, but
  v0.6.0 only tells B and D apart.

GPL v3 or later, same as NanoVNA-D.
