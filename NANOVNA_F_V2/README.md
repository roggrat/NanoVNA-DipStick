# DipStick for the NanoVNA-F V2 (experimental)

DipStick as its own firmware for SYSJOINT's **NanoVNA-F V2** (4.3" touch screen,
50 kHz to 3 GHz). The screens and the analyzer are the same source files the
NanoVNA-H4 build uses (`vna_modules/dt_*.c`), drawn at one and a half times the
size so they fill the 480 x 800 panel edge to edge.

The F V2 ships with closed firmware. It most likely should have been open source
from the start: the NanoVNA-F before it ran a FreeRTOS version of
[edy555's GPL NanoVNA firmware](https://github.com/ttrftech/NanoVNA), and that
source [was published](https://github.com/flyoob/NanoVNA-F). Anyway, now it has
open firmware: this port is written from scratch for the board, and everything
we learned about the hardware is in the notes below.

**Status: experimental.** It runs on a Rev.D unit and in a simulator of the
board. The current build, **V0.15**, is a pre-release on the
[Releases page](https://github.com/HamRadioDude/NanoVNA-DipStick/releases).
Expect rough edges.

**Check your screen ID first.** F V2 units are built with several different LCD
panels. Switch the unit on holding the middle key: the top line of the update
screen ends in `LCD:` and six digits. `LCD:004000` is the panel this port was
written and tested on. From V0.12 DipStick also carries the settings for the
other panels the stock firmware (v0.6.5) knows, and picks by ID the way the
stock firmware does. `LCD:008000` has since worked on a Rev.C unit (olibob)
and on an F V3 (anribeson); **the other IDs are untested on real units so
far**. Please report how yours behaves, with its ID (Settings → About shows
it too). See *Other screens* below.

**Rev.C units need their own build.** Their processor has 64 KB of RAM. The
standard file needs 96 KB, so on a Rev.C it stops at `Running APP...`, whatever
the screen ID. To tell which one you have, look at the **stock** firmware's About
screen before installing: the Hardware line says `Rev.C` or `Rev.D`. See
*Building* below.

**User manual:** [DipStick for NanoVNA-F V2 User Manual (PDF)](../doc/DipStick-FV2-User-Manual.pdf).

| Main menu | Antenna Check | Charts |
|---|---|---|
| ![Main menu](../doc/dt-fv2/menu.png) | ![Antenna Check](../doc/dt-fv2/antenna-check.png) | ![Charts](../doc/dt-fv2/charts.png) |

Working: Antenna Check, Multi-band Scan, Tune Mode, Cable Check, Coax Test, the
charts, the open / short / load calibration wizard, saved results, settings.

Not yet: brightness control (the backlight is full on), USB, PORT 2 (S21),
turning the screen over.

## Installing, and going back

The download is called `NanoVNA-FV2_DipStick-Vx.xx.bin`, so you can tell versions
apart. The F V2's built-in updater expects a file called **`update.bin`**, so
the file has to be renamed before it is copied over. The updater itself is never
touched, so you can always go back.

**Before you start:** download SYSJOINT's stock firmware for your unit from
their website and keep it somewhere safe. That file is your way back.

1. **Rename** the download to `update.bin`.
   - Windows: right-click the file → Rename. If you can't see the `.bin` ending,
     turn on View → File name extensions first, or you will end up with
     `update.bin.bin`, which the unit will not pick up.
   - Mac: click the file, press Return, type `update.bin`.
2. Switch the F V2 **off**. **Hold the middle key** (the square one) and switch
   it on, with the USB cable plugged into the computer. A small drive appears
   on the computer.
3. **Copy `update.bin` onto that drive.** If the computer asks whether to
   replace a file, say yes. Wait until the copy has finished, give it a few
   more seconds, then eject the drive.
4. Switch the unit **off and on**. DipStick starts.

**To go back to the stock firmware**, do exactly the same with SYSJOINT's file,
renamed `update.bin`.

Tested on one Rev.D unit (stock firmware v0.6.5, screen ID `004000`). If the
screen stays blank or scrambled after installing, go back to stock the same way
and please open an issue with your screen ID. As with any third-party firmware,
you install it at your own risk.

**Keep a copy of the stock firmware your unit came with before you install.**
One unit bought in September 2026 was reported to ship with stock v0.6.6, which
is not on SYSJOINT's website at the time of writing, and not to work with the
older v0.6.5 file (issue #30). If yours shows v0.6.6, ask the seller for that
file first: without it there may be no way back to the stock firmware.

### Other screens

The stock firmware reads three ID bytes from the LCD at start-up and sends one
of six register sets. DipStick V0.12 and later does the same:

| Screen ID | What DipStick sends | Tested on a real unit |
|---|---|---|
| `004000` | The first panel's set (OTM8009A type) | Yes |
| `008000` | NT35510-type set | No |
| `008000`, right key held at power-on | A second NT35510-type set. The stock firmware uses it when the update drive holds a file `lcd.txt` containing `1` | No |
| `A080xx` | NT35510-type set | No |
| `B08000` | NT35510-type set for 480 x 854 glass | No |
| `xx82xx` | NT35510-type set | No |
| anything else | The first panel's set, as V0.11 and earlier did | |

If your unit shows `LCD:008000` and the picture is wrong, look on the update
drive for a file called `lcd.txt`. If it is there, switch on holding the right
key and say in your report whether that fixed it.

DipStick keeps its settings and calibrations in the second half of the
processor's flash (from `0x08080000`). The stock firmware keeps its own in the
first half (`0x08048000` to `0x0807FFFF`), which DipStick does not write to.

## Using it

Left and right keys move, the middle key selects, holding the middle key goes
back. Touch works everywhere too. The first start asks for three taps to line
the touch panel up. Then start with **Calibrate**: nothing is calibrated out of
the box.

### Your call sign on the main menu

As with the stock firmware, put a text file called `callsign.txt` on the update
drive (the one `update.bin` goes on, see *Installing*) and switch the unit off
and on. Its text appears on the main menu, above the keys. Up to 50 characters,
plain letters without accents; a longer file is ignored, as stock does. For
example: `N0CALL Alex alex@example.com`. Delete the file to remove the line.
DipStick only reads the drive, it never writes to it. Tested on a Rev.C unit and
on a Rev.D unit. The F V3 build leaves it out for now: how that unit's drive
chip is wired has not been checked.

## Building

Needs only `arm-none-eabi-gcc` (with newlib-nano):

    make -C NANOVNA_F_V2

The result is `NANOVNA_F_V2/build/NanoVNA-FV2_DipStick-<version>.bin`, for Rev.D.

**Rev.C** has a different processor (64 KB RAM) and screen, so it needs its own
build: `make -C NANOVNA_F_V2 REVC=1`, giving `NanoVNA-FV2-RevC_DipStick-<version>.bin`.
It has been tested on one unit (screen ID `008000`). Do not mix the two files up.
It leaves the screen as the bootloader set it up, so *Other screens* above does
not apply to it. It keeps its settings at `0x0803C000` to `0x08046FFF`, inside the program area:
the stock firmware overwrites them. So after going from stock to DipStick, redo
the touch calibration and the calibrations. On the unit tested, updating DipStick
keeps both.

| File | What it is |
|---|---|
| `dipstick.c` | The firmware under the screens: sweeps, one-port calibration, storage, keys, touch. It supplies the NanoVNA-D names that `dt_ui.c` and `dt_analyzer.c` are written against |
| `hw.c` | Board support: clock, screen, keys, touch, battery, flash |
| `rf.c` | Signal source, receiver switching and sampling |
| `rf_v3.c` | The same for the NanoVNA-F V3 (experimental, see below) |
| `dt_fonts_x15.c` | The DipStick fonts at one and a half times size (`tools/dtfont.py NANOVNA_F_V2 1.5`) |
| `otm8009a_init.h` | Register set for the LCD panel with screen ID `004000` |
| `lcd_panels.h` | Register sets for the other LCD panels, by screen ID |

No interrupts and no RTOS: one loop sweeps, reads the keys and draws.

## NanoVNA-F V3 (experimental build)

`make -C NANOVNA_F_V2 V3=1` builds `NanoVNA-FV3_DipStick-<version>.bin` for
SYSJOINT's **NanoVNA-F V3**. Nobody on the project has one, so it depends on
V3 owners who are willing to test and report back.

**What has run on a real V3 so far:** the first build, V0.1, on one unit
(Rev.B board, MAX-type synthesizers, screen ID 008000), tested by anribeson.
The screen and the touch panel work, it calibrates, it read antennas the tester knows
well and a 50 ohm load correctly after calibrating, and going back to the
stock firmware worked. Boards with LMX-type synthesizers have not been tried.

What it is built from: the F V2 port, plus a new signal file (`rf_v3.c`)
written from what the V3's stock firmware (App v0.6.0) sends to its chips. The
stock firmware was run in an emulator and its output recorded; the new code's
output was compared with it for 370 frequencies and for the start-up sequence,
on both kinds of V3 board, and matches (with one intended difference, noted in
`rf_v3.c`). That shows the chips get the same settings. It does not show that a
measurement works: the receiver, the switches and the timing can only be
checked on a real unit. On the one unit tested so far, they work.

Before you try it:

- Install it the way you install SYSJOINT's own `update.bin` on your V3, and
  keep their `update.bin` at hand: copying it back the same way returns the unit
  to stock. The bootloader is not touched. Both directions worked on the unit
  tested.
- Your stock settings and calibrations live in files on the unit's drive and are
  left alone. DipStick keeps its own at `0x0803C000` to `0x080477FF`, inside the
  program area, so going back to stock and then to DipStick again starts fresh.
- Range is 50 kHz to 6.3 GHz from V0.6 on (3 GHz before), reflection (port 1)
  only, like the F V2 port. The stock firmware covers the same range.
- The start screen says which synthesizers it found (`LMX type` or `MAX type`).
  LMX-type boards tune in 1 Hz steps. On MAX-type boards the test signal lands
  within half a synthesizer step of the frequency asked for: 5 kHz from
  2955 MHz up, less in proportion lower down (78 Hz at 14 MHz, 39 Hz below
  1.88 MHz). Up to V0.2 every frequency was rounded to 10 kHz there.
- Hold the **left key** while switching on for the board check screen (V0.6):
  see below.
- From V0.7 the unit is a USB serial port while DipStick runs: screen capture,
  keys, touch and sweeps from a computer. See below.
- The backlight runs at full brightness, and the buzzer is not used.
- The picture fills the panel: 480 x 798 of its 480 x 800 pixels.
- Calibrate before you judge a reading: nothing is calibrated out of the box.

If you test it, open an issue with: what the start screen says, the screen ID
from the About line, whether the screen and touch work, and what Antenna Check
shows after a calibration with a 50 ohm load fitted. If inductive and capacitive
loads read swapped, say so: that is one of the things that could not be checked.

### V0.7: USB serial port, screen capture, control from a computer

**V0.7.1** is V0.7 with one fix: in Multi-band Scan, a row with signal squares
no longer writes its frequency range under them. The range is left off such a
row when there is no room. Seen fixed on the same unit.

**V0.7.2** lines up the frequencies and gain steps on the board check screen.
Seen on the same unit.

**V0.7.3** lets keys sent by the computer work on the board check screen, so the
middle key can leave it from there too. Seen on the same unit.

**V0.7 has run on one unit: Rev.B, MAX-type synthesizers, screen ID 008000.**
No LMX-type unit has run it, and no unit with another screen type. It is V0.6
with a USB port added; nothing in the measuring or the screens was changed.

While DipStick runs, the unit is a USB serial port (ID 0483:5740, named
"NanoVNA-F V3 DipStick"). No key has to be held. Send a line ending in a
carriage return; the answer is that line, the answer itself, then `ch> `, as on
the other NanoVNAs. One command at a time: wait for `ch> ` before the next.

| Command | What it does |
|---|---|
| `version` | Firmware name, synthesizer type, screen ID, and the three clock registers that decide where USB's 48 MHz comes from |
| `capture` | The screen as it is: 800 rows of 480 pixels from the top, two bytes a pixel, high byte first (5 bits red, 6 green, 5 blue). 768,000 bytes |
| `capture rle` | The same picture as runs: two bytes of colour, then one byte, the run's length less one. A menu screen is about 70 KB |
| `key l`, `key m`, `key r` | Presses the left, middle or right key. A second word (`key m long`) holds it 0.8 s |
| `touch x y`, `release` | A finger down at that pixel of the picture, or moved there; then lifted |
| `sweep` | Start, stop and points of the sweep the screen is running |
| `frequencies`, `data` | Its frequencies, and its last readings as `real imaginary` lines |
| `scan start stop points` | Measures now, 50000 to 6300000000 Hz and 1 to 1001 points: `frequency real imaginary` a line. Changes nothing the screens use |
| `cal` | `applied start stop points`, or `none` |
| `lcdread row words` | Words read from one row in one go, in hex: a diagnostic for a faster capture |

- Readings from `data` and `scan` are corrected when a calibration is applied.
  A scan outside the calibrated range uses the nearest end of it.
- A key or a touch stays down until the screen has read it, so one sent while
  the unit is busy is not lost. `scan` waits for the screen's own sweep to end.
- Reading the screen takes about 2 s, and the unit pauses its sweep meanwhile.
- The board check screen has a line saying how far the computer got with the
  port: useful in a report if the port does not appear.
- This is the build's only interrupt. If the computer stops reading, or the
  bus is stuck in reset, the unit carries on after at most a second.

On that unit: the port appears a few seconds after power-on, `capture` and
`capture rle` give the same correct picture, the keys act, and scans of 101
points (1.25 s) and of 201 points over the whole range (2.4 s) come back whole.
`touch` works too (tried with V0.7.1). The clock registers it reports
(`8831640A 02000000 0000030D`) suggest its bootloader leaves USB on the chip's
internal 48 MHz oscillator, as the stock firmware sets it; the firmware also
sets the crystal-derived clock, for a bootloader that does not.

Before it went on the unit it was checked in an emulator with a model of the
USB controller and a scripted computer, on both board types: enumeration,
every command, a captured picture compared with what was drawn, a computer
that stops reading, a re-plug, and a bus held in reset. The checks listed for
V0.6 below were repeated and give the same results, and the F V2, F V2 Rev.C
and original F images build byte for byte as before.

### V0.6: to 6.3 GHz, more bands, board check

**V0.6 has run on one unit: Rev.B, MAX-type synthesizers, screen ID 008000.**
It installs and starts, the board check shows signal on all six rows, and after
touch calibration and calibrating, a 50 ohm load and antennas read as expected.
No figures were written down, and no LMX-type unit has run it. It is V0.2 with
the changes below. The tuning arithmetic for MAX-type boards, the range to
6.3 GHz and the extra bands come from a separate port that ran on the same unit
as its V0.2 to V0.5; the code here is that work moved onto `rf_v3.c`.

- **Range 50 kHz to 6.3 GHz.** LMX-type boards send the oscillator straight
  out above 3.2 GHz and raise the output level from 3.7 GHz; MAX-type boards
  raise it from 5.3 GHz (synth 1) and 4.3 GHz (synth 2). All as the stock
  firmware does. Above 5955 MHz a MAX-type board runs synth 2's oscillator past
  the 6000 MHz the chip is rated for, to 6345 MHz at most; so does the stock
  firmware.
- **Bands.** Three more groups after the four the F V2 has:

  | Group | Rows |
  |---|---|
  | Wi-Fi / Microwave | Wi-Fi 2.4 (2400 to 2500 MHz), Wi-Fi 5 (5150 to 5895), 13cm (2300 to 2450), 9cm (3300 to 3500), 5cm (5650 to 5925) |
  | LTE / Cellular | LTE 600 (617 to 698 MHz, band 71), 700 (698 to 803: 12, 13, 14, 17, 28), 800 (791 to 862: 20), 850 (814 to 894: 5, 26), 900 (880 to 960: 8), 1800 (1710 to 1880: 3), 1900 (1850 to 1995: 2, 25), 2100 (1920 to 2200: 1, 4, 66), 2600 (2496 to 2690: 7, 38, 41), 3500 (3400 to 3800: 42, 43, 48) |
  | LF / MF | 2200m (135.7 to 137.8 kHz), 630m (472 to 479 kHz) |

  Each LTE row spans the uplink and the downlink of the bands named. Every
  band, group and calibration row shows its frequency range. Many Wi-Fi
  antennas have RP-SMA plugs: those need an adapter, and the adapter has to be
  on the port when you calibrate.
- **Calibration ranges.** Six: HF (1.5 to 31 MHz), VHF / UHF (45 to 475 MHz),
  LTE low / LoRa (475 to 1000 MHz; it starts at 800 MHz on the F V2), 1 to
  3 GHz, 3 to 6.3 GHz, and LF / MF (50 to 1500 kHz), plus "This band only".
  Seven calibrations fit the space by keeping the three tables one port needs.
  **Calibrations saved by V0.2 are not read: calibrate again.** Saved results
  from V0.2 are not shown either. Settings and the touch calibration keep
  their format.
- **Board check.** Hold the left key while switching on. The screen shows the
  synthesizer type, the screen ID, whether each Si5351 answers, whether the
  receiver is sampling, and the signal level on the reference, port 1 and
  port 2 at 100 kHz, 10, 145, 1000, 2450 and 5800 MHz, with the receiver gain
  step in use. It runs until the middle key is pressed and needs no
  calibration. A photograph of it is the most useful thing to attach to a
  report. (The right key at power-on is taken: it picks the second register
  set for screens that answer 00 80 00.)
- **MAX-type boards:** synth 1 is switched off while the Si5351 is the source
  (below 23.5 MHz), as the stock firmware does, and the wait after each
  frequency is 3 ms instead of 6 ms. LMX-type boards keep 6 ms.

How V0.6 was checked before it went on that unit, in an emulator and a
simulator:

- LMX-type: at 40 frequencies from 50 kHz to 6.3 GHz and at 36 more on the
  chip's range boundaries, every register gets the same final value as from
  the stock firmware.
- MAX-type: the same at 40 frequencies, apart from what is meant to differ:
  each synth is sent its own register 2, and at three frequencies off the
  10 kHz grid the first mixer signal goes on its nearest step, where the stock
  firmware leaves the receiver up to 47 Hz off its 150 kHz. Synth 1 also gets
  its switch-off words at the very first low-band frequency, where the stock
  firmware sends them only on coming back from above 23.5 MHz.
- 9058 frequencies on each board type, decoded back from the registers: the
  two signals are 44.99 MHz apart to within 1 Hz, every oscillator is inside
  the range allowed for, and the output levels are the stock firmware's.
- Below 3 GHz, LMX-type boards are sent exactly what V0.2 sent (2004
  frequencies), and MAX-type boards too at every frequency on the 10 kHz grid
  from 23.5 MHz up (1500 frequencies).
- The image starts in the emulator on both board types, with and without the
  board check, and reaches the main menu.
- Simulator: 165 tests with `-DDT_FV3` added to the F V2 flags, 57 of them for
  the range, the bands and the calibration ranges. The H4, V2, F V2 and Lite
  suites pass as before, and the F V2, F V2 Rev.C and original F images are
  byte for byte what they were.

What is known about the V3 hardware, all from the stock firmware:

| Part | What it is |
|---|---|
| Processor family, clock, screen bus, panels, keys, touch, battery pin | As on the F V2 Rev.D (same pins, same screen register sets by ID) |
| Backlight, buzzer | PA2 (timer 2, channel 3), PA10 (timer 1, channel 3) |
| Signal, 23.5 MHz and up | Synth 1. Synth 2 runs 44.99 MHz above it |
| Signal below 23.5 MHz | Si5351 A (I2C on PB8, PB9), output 1; synth 2 still 44.99 MHz above |
| Second mixer | Si5351 B (I2C on PB0, PB1), output 0, 44.84 MHz. The receiver's output is 150 kHz |
| Board type | PC12 high: LMX2572-type synthesizers (PB13 clock, PB15 data, PE3 and PE2 selects). PC12 low: MAX2870-type (PE3 data; PE4, PE2 and PE5, PE6 clock and latch) |
| Synthesizer reset | PA9, pulsed at start-up; PB12 held high |
| Source select | PA7 high from 23.5 MHz up |
| Receiver gain | PC1, PC2, four steps |
| Receiver input | PC3 high for the first reading, low for the second; PC4, PC5, PA1, PA5 low for both |
| Port 2 | PC3 low; PC4, PC5, PA1, PA5 high: what the stock firmware sets for its port 2 reading. Used by the board check only, and not tried with a cable between the ports |
| Sampling | ADC1 channel 6 (PA6), 1.5 MHz |

Not known yet: which reading is the reference (taken as the first), the
hardware revisions (the stock firmware names Rev.B to Rev.H), and the size of
the flash. (On one Rev.B unit the separate port mentioned above kept its data
in the second bank at `0x08080000` and found it again after power cycles, so
that unit has more than 512 KB. This build does not rely on it.)

## Hardware notes (Rev.D)

The board is undocumented. These notes were worked out on a Rev.D unit and from
how its stock firmware drives the hardware. No SYSJOINT code is included here;
the LCD panel's register settings are the values their firmware sends.

| Part | What it is |
|---|---|
| Processor | Artery AT32F403AVGT7 (Cortex-M4, 1 MB flash in two banks, 96 KB RAM), 12 MHz crystal, run at 168 MHz |
| Screen | 480 x 800 IPS, 16-bit parallel bus (FSMC NE1, register select on A16), reset on PD13. Controller: OTM8009A type on screen ID `004000`; other units have NT35510-type panels (see *Other screens*) |
| Touch | Resistive, XPT2046-type controller |
| Low-band source | Si5351 (24 MHz reference), below 135 MHz: CLK1 is the test signal, CLK0 the same plus 150 kHz |
| High-band source | Two synthesizers with the HMC830 register set (24 MHz reference), 135 MHz up: one for the test signal, one for the same plus 150 kHz |
| Receiver | One mixer; its 150 kHz output goes to the processor's ADC, sampled at 1.5 MHz (10 samples a cycle) |
| Storage | 16 MB SPI flash (the bootloader's drive). DipStick only reads `callsign.txt` from it |

Flash layout: bootloader `0x08000000` (64 KB), application `0x08010000`, stock
firmware's settings `0x08048000` to `0x0807FFFF`, second bank `0x08080000` (512 KB).

| Signal | Pin |
|---|---|
| Keys left / middle / right (pressed = high) | PC9 / PC8 / PC7 |
| LCD data, control | FSMC: PD0, 1, 4, 5, 7, 8, 9, 10, 11, 14, 15 and PE7 to PE15 |
| LCD reset / backlight (timer 1 channel 3) | PD13 / PA10 |
| Touch SCK / MISO / MOSI / select | PB3 / PB4 / PB5 / PD6 |
| SPI flash select | PE1 |
| Battery, half its voltage (ADC channel 10) | PC0 |
| Receiver output (ADC channel 6) | PA6 |
| Si5351 I2C SCL / SDA | PB8 / PB9 |
| Synthesizer 1 (test signal) SEN / SCK / SDI | PE2 / PE4 / PE3 |
| Synthesizer 2 (local oscillator) SEN / SCK / SDI | PE6 / PE5 / PE3 |
| Source select: Si5351 / synthesizers | PA7 = 1, PB1 = 0 / PA7 = 0, PB1 = 1 |
| Receiver gain, two bits | PC1, PC2 |
| Receiver input: reflection bridge / PORT 2 | PA5 = 1, PB0 = 0 / PA5 = 0, PB0 = 1 |
| Bridge: reference / test port / internal standard | PC3, PC4 = 0, 1 / 0, 0 / 1, 0 |
| Board version straps | PA1, PA3, PA4 |

A reflection reading is the test-port reading divided by the reference reading,
taken one after the other on the same receiver. The usual open / short / load
correction does the rest.

Still unknown: PA8 (the stock firmware raises it while sweeping), PB7, PC5, PC10
and PC12 (set at start-up; DipStick holds them at the levels the stock firmware
leaves), and a separate chip on SPI2 (select PB12, ready PD12, reset PA9) that
DipStick does not use.

GPL v3 or later, same as NanoVNA-D.
