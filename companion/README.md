# DipStick Companion

A desktop program for a NanoVNA-F V3 running the DipStick firmware (V0.7 test 2 or later). Over the
unit's USB cable it:

- shows the unit's screen, and saves it as a PNG;
- presses the unit's three keys and its touch screen (click or drag on the picture);
- runs sweeps over any range from 0.05 to 6300 MHz, up to 1001 points, and draws SWR, return loss
  and a Smith chart, with a readout of any point;
- reads the sweep the unit's own screen is running;
- saves sweeps as CSV or Touchstone (.s1p).

Files are saved in a `DipStick` folder inside your Pictures folder.

## Build and run

Needs Rust (https://rustup.rs). On Linux also the usual window-system packages, on Debian or
Ubuntu: `libxkbcommon-dev libwayland-dev libgl1-mesa-dev`.

    cargo run --release

    cargo run --release -- --demo        # no unit: a simulated one
    cargo run --release -- --port COM5   # a named serial port
    cargo run --release -- --ports       # list likely ports

On Linux your user needs access to the serial port (usually membership of the `dialout` group).

Keyboard: left and right arrows are the unit's left and right keys, Enter its middle key, Backspace
the middle key held (back).

## Status

Built and run on macOS. For Windows and Linux the code type-checks (`cargo check --target`), but it
has not been run there. The workflow in `.github/workflows/companion.yml` builds it on all three.

Readings are corrected by the unit's calibration when one is applied; the program says which.
Impedances assume a 50 ohm reference.

## The unit's commands

The serial port (USB ID 0483:5740) takes a line ending in a carriage return and answers with that
line, the answer, and `ch> `. One command at a time.

| Command | Answer |
|---|---|
| `version` | firmware name, synthesizer type, screen ID |
| `capture` | the screen: 800 rows of 480 pixels, two bytes each, high byte first (RGB 5-6-5) |
| `capture rle` | the same as runs: two bytes of colour, one byte of run length less one |
| `key l` / `m` / `r` (`long`) | presses a key; `long` holds it 0.8 s |
| `touch x y`, `release` | a finger down at that pixel of the picture, then lifted |
| `sweep`, `frequencies`, `data` | the sweep the screen is running and its last readings |
| `scan start stop points` | measures now: `frequency real imaginary` a line |
| `cal` | `applied start stop points` or `none` |
