# DipStick for the NanoVNA-F V3 (experimental)

DipStick as its own firmware for SYSJOINT's **NanoVNA-F V3** (4.3" touch screen,
up to 6.3 GHz). It is the [NanoVNA-F V2 port](../NANOVNA_F_V2/) with the F V3's
own signal source, receiver and screen start-up: the program, the board support
and the fonts are the F V2 port's files, built with `-DDT_FV3`; this folder adds
`rf.c` and `panels.h`.

**Status: runs on one Rev.B unit. There it passes its board check, the open,
short and load calibration completes on every range and is still there after
a power cycle, touch and the three keys work, the calibration load reads back
as an SWR close to 1.0 (above 1 GHz too), and a dual-band handheld antenna
shows its dip in the 70 cm band. Its accuracy against a known mismatch other
than the calibration load has not been measured, and the Rev.D board has not
been tried. All of that was with V0.4, up to 3 GHz. V0.5 widens the range to
50 kHz to 6.3 GHz: it starts on the same unit and its board check shows signal
on all six rows, 100 kHz and 5800 MHz included (the levels were not noted).
After recalibrating, its owner reports that the Wi-Fi and LTE bands read fine;
no figures were recorded, and LF / MF has not been reported on.** The F V3 is undocumented, so the hardware was worked out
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

Frequency range here: **50 kHz to 6.3 GHz** from V0.5, the range the stock
firmware accepts (V0.4 and earlier: 1 MHz to 4 GHz). DipStick keeps frequencies
in 32 bits, which stops just above 4 GHz, so this build alone keeps them in 64.

What V0.5 adds for that range:

- **Bands.** Three more groups after "Other services": **Wi-Fi / Microwave**
  (Wi-Fi 2.4, 2400 to 2500 MHz; Wi-Fi 5, 5150 to 5895 MHz; 13 cm; 9 cm; 5 cm),
  **LTE / Cellular** (ten rows, below) and **LF / MF** (2200 m, 630 m). They are in the band list, the multi-band scan
  and Tune like every other band. The 6 GHz Wi-Fi band (5925 to 7125 MHz) is
  not there: most of it is above what the hardware reaches.
- **Frequencies on the lists.** Every band row shows the band's edges after its
  name ("20m 14–14.35 MHz", "Wi-Fi 5 5150–5895 MHz"), in the band list and in
  the multi-band scan, and every group row shows what the group spans. Where a
  row has no room for it, it is left out.
- **Calibration ranges.** Two more, and the upper ranges are named for what
  they cover: **LTE low / LoRa** (475 to 1000 MHz; on the other ports this
  range starts at 800 MHz, here it starts where VHF / UHF ends so that LTE 600
  and 700 are inside it), **LTE / Wi-Fi 2.4 / 23cm** (1 to 3 GHz, as before),
  **Wi-Fi 5 / 9cm / 5cm** (3 to 6.3 GHz) and **LF / MF** (50 kHz to 1.5 MHz). A range has
  201 points, which on 3 to 6.3 GHz is one every 16.5 MHz, so for a narrow
  band up there "This band only" gives the closer calibration.
- **One frequency** (Tune, number pad): anything from 50 kHz to 6300 MHz.

The LTE rows are named by frequency class, and each spans the uplink and the
downlink of the 3GPP bands in it:

| Row | MHz | 3GPP bands |
|---|---|---|
| LTE 600 | 617 to 698 | B71 |
| LTE 700 | 698 to 803 | B12, B13, B14, B17, B28 |
| LTE 800 | 791 to 862 | B20 |
| LTE 850 | 814 to 894 | B5, B26 |
| LTE 900 | 880 to 960 | B8 |
| LTE 1800 | 1710 to 1880 | B3, and the uplink of B4 / B66 (AWS) |
| LTE 1900 | 1850 to 1995 | B2, B25 |
| LTE 2100 | 1920 to 2200 | B1, and the downlink of B4 / B66 (AWS) |
| LTE 2600 | 2496 to 2690 | B7, B38, B41 |
| LTE 3500 | 3400 to 3800 | B42, B43, B48 (CBRS) |

Ten is the most rows a group holds, so B40 (2300 to 2400 MHz, inside the 13 cm
row's view), the 1500 MHz bands and B46 (the Wi-Fi 5 row) have no row of their
own; Tune reaches any of them by frequency. The band list was limited to 31
bands by the five bits the last-used band is stored in; this build stores it
in a byte of its own and has 41.

**Calibrate again after installing V0.5.** Its saved calibrations hold wider
frequencies, so the ones saved by V0.4 and earlier are not read. Settings and
the touch calibration carry over.

Wi-Fi antennas mostly have **RP-SMA** plugs. An RP-SMA plug has no centre pin,
so on this unit's SMA socket it screws on but connects nothing and reads as
"No load"; it needs an RP-SMA to SMA adapter, calibrated with the adapter on.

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
  the signal level on the reference, PORT 1 and PORT 2 paths at 100 kHz, 10,
  145, 1000, 2450 and 5800 MHz (from V0.5; the first three only before that)
  with the receiver gain step used, and which keys the firmware sees held.
  (V0.4 alone also listed the reference level at each of the four gain steps.)
  It stays up until you press the middle key. A photo of that screen is the most useful thing to send with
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
   - Tuning: at 41 frequencies from 50 kHz to 6.3 GHz, on each board version,
     and at 36 more on Rev.D placed on and 1 Hz either side of each point where
     the LMX2572 settings change, the divider, output level and frequency
     values sent to the Si5351 and to both synthesizers are the same as the
     stock firmware's. The exception is Rev.B below 1 MHz at frequencies that
     are not on its tuning step, where this port's rounding rule (see "What we
     know about the hardware") picks a test signal a few tens of hertz from the
     stock firmware's. Two differences in where the values go: on coming back to the low
     band this port repeats the Si5351's full switch-on sequence, where the
     stock firmware sends part of it; and on Rev.B each MAX2871 is always sent
     its own register 2, where the stock firmware sends the normal value to the
     second chip only.
   - The stock firmware's rules for the wider range, found by running it across
     the range and closing in on each change: the Si5351 output is divided by 64
     up to 500 kHz and by 8 from there up to 4 MHz; on Rev.B the first mixer
     synthesizer's output level goes up a step from 4300 MHz and the test
     signal's from 5300 MHz; on Rev.D the level goes up from 3700 MHz. Rev.B's
     oscillators are rated to 6000 MHz; like the stock firmware this port runs
     them up to 6345 MHz for the top 345 MHz of the range.
   - Rev.B, register 2: the stock firmware lowers a MAX2871's charge pump
     current while that chip's output is between 2569.001 and 2783.999 MHz
     (found by running it at 18 frequencies around the edges). This port does
     the same from V0.3, judged by the frequency the chip really puts out.
   - Start-up: the same register loads for both Si5351s, the MAX2871s and the
     LMX2572s.
   - Screen: for each of the six panels, the same register stream as the stock
     firmware, except the orientation entry (portrait for DipStick).
2. **By the numbers.** 6,058 frequencies from 50 kHz to 6.3 GHz were put
   through the tuning code on each board version and the chips' registers
   turned back into frequencies. On every one the oscillators are inside the
   ranges above, the output levels and register 2 follow the stock firmware's
   rules, and the receiver's first mixer signal sits 44.99 MHz above the test
   signal: exactly on Rev.B and above 23.5 MHz on Rev.D, within 0.33 Hz below
   that. On Rev.D the test signal is within 0.3 Hz of the frequency asked for;
   on Rev.B within half a tuning step (5 kHz at most).
3. **Whole program.** The firmware boots in the emulator on both board versions,
   shows the board check, skips touch calibration on a key press and runs its
   sweep loop with the main menu drawn.
4. **Screens.** The PC simulator tests (`tools/sim/dt_sim.c`) pass built for the
   F V3, as they do for the F V2. Built for the F V3 they include 57 tests of
   the wider range: the three new groups and their bands, the frequencies shown
   on the rows, calibrating 3 to 6.3 GHz and LF / MF, a Wi-Fi 5 antenna check,
   and the number pad's limits.

Not checked on a unit: measurements below 1 MHz (the board check does show
signal at 100 kHz on the Rev.B unit tried), settling times, and measurement
quality against a known mismatch. Above 3 GHz the only evidence is the report
above that the Wi-Fi and LTE bands read fine.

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
| Receiver gain, steps 0 (lowest) to 3 | PC1 (weight 2), PC2 (weight 1) |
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
(39 Hz below 1.9 MHz, where the step is 78 Hz), and the receiver always sees
exactly 150 kHz. In a narrow low band the sweep's points are closer together
than that step, so neighbouring points measure the same frequency: across the
2200 m view (4.2 kHz) there are 54 different frequencies under its 201 points.

**Receiver gain (from V0.3).** The stock firmware measures reflection at the
lowest of the four gain steps, where the reference fills about a fifteenth of
the converter's range on the unit tried, and lets the step follow the signal
only for its PORT 2 reading. This port lets it follow the signal for reflection
too, with the stock firmware's limits: a step down when a sample comes within
50 counts of either end of the range, a step up while the readings span fewer
than 500 counts. Reference and PORT 1 are always read at the same step, so the
gain drops out of their ratio. The board check shows the step in use (`g0` to
`g3`). On the unit tried the steps are uneven: at 145 MHz the reference rises
5.6, 3.9 and 10.2 dB from one step to the next (19.7 dB in all), and a reading
taken 1 ms after a change of step matches one taken 100 ms after it within
0.1 dB. With the ports open that unit settles on the top step, with the
reference 4 to 8 dB below full scale.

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
