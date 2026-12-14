# DipStick for the NanoVNA-F V3, with a companion app

This is a fork of [HamRadioDude/NanoVNA-DipStick](https://github.com/HamRadioDude/NanoVNA-DipStick),
the easy antenna-analyzer firmware for NanoVNAs. This fork's `main` carries work on the
**SYSJOINT NanoVNA-F V3** that is not upstream yet:

- **Firmware V0.7.2** for the F V3: 50 kHz to 6.3 GHz, 43 bands, a board check screen, and a USB
  serial port for screen capture and control from a computer.
- **DipStick Companion**, a desktop program (Rust; Windows, macOS, Linux) that shows the unit's
  screen, presses its keys and touch screen, and runs sweeps over USB.

Everything else here is upstream's, unchanged. Upstream's own README, which covers the H4 and the
other models, is [README-DipStick.md](README-DipStick.md).

**Experimental.** All of this has run on exactly one unit: a Rev.B board with MAX-type
synthesizers and screen ID 008000. No LMX-type unit and no other screen type has run it.

## The unit's screen, captured over USB

| Antenna Check, 23 cm | Trim hint | CW target |
|---|---|---|
| ![Antenna Check](screenshots/unit-antenna-check.png) | ![Trim hint](screenshots/unit-antenna-check-trim.png) | ![CW target](screenshots/unit-antenna-check-cw.png) |

These are the pixels the unit's panel holds, read back by the `capture` command.

The band groups, and Multi-band Scan in six of them. One antenna (for 23 cm) was connected, so
most bands read HIGH:

| Band groups | HF | VHF / UHF |
|---|---|---|
| ![Band groups](screenshots/unit-band-groups.png) | ![HF](screenshots/unit-scan-hf.png) | ![VHF / UHF](screenshots/unit-scan-vhf-uhf.png) |

| LoRa / ISM | Other services | Wi-Fi / Microwave |
|---|---|---|
| ![LoRa / ISM](screenshots/unit-scan-lora.png) | ![Other services](screenshots/unit-scan-services.png) | ![Wi-Fi / Microwave](screenshots/unit-scan-wifi-microwave.png) |

| LTE / Cellular |
|---|
| ![LTE / Cellular](screenshots/unit-scan-lte.png) |

The scan pictures were taken with V0.7.1, stepping through the groups from the computer with the
`touch` command.

## The companion app

Connected to the unit: its screen on the left (click it to touch, or use the key buttons), a scan
on the right. This scan was outside the unit's calibrated range, so the trace is off the scale.

![The app connected to the unit](screenshots/app-on-unit.png)

With the app's built-in simulated unit (`--demo`), showing what the three charts look like on a
matched antenna:

| SWR | Return loss | Smith chart |
|---|---|---|
| ![SWR](screenshots/app-demo-swr.png) | ![Return loss](screenshots/app-demo-return-loss.png) | ![Smith chart](screenshots/app-demo-smith.png) |

It can also run firmware files with no unit at all: choose **Simulator** at the top right, then the
built-in V0.7.2 or **Open a firmware file…** (or drop a `.bin` on the window). The file's own code
runs on a simulated F V3 board, with working keys, touch screen and USB port. There is no radio
in it, so its readings mean nothing.

Build and run it (needs [Rust](https://rustup.rs)):

    cd companion
    cargo run --release

More in [companion/README.md](companion/README.md). It has been built and run on macOS only; for
Windows and Linux the code type-checks but has not been run.

## Board check

A screen that tests the hardware without needing a calibration: the synthesizer type, the screen
ID, both Si5351 chips, the receiver, the signal level at six frequencies, the keys and the USB port.

1. Switch the unit off.
2. Hold the **left key** and switch on. Let go when the board check appears.
3. Press the **middle key** to leave it and carry on to the normal start screen.

(The other two keys do something else at power-on: the middle key is the bootloader's update mode,
and the right key picks the second register set for the screen.)

This is the one unit tested:

![Board check on the unit](screenshots/unit-board-check.png)

It also runs in the companion app's simulator: **Simulator**, then **Switch on with the left key
held (board check)**. The simulated receiver hears one steady tone, so every level reads the same.

![Board check in the simulator](screenshots/app-simulator-board-check.png)

## Installing the firmware

Download `NanoVNA-FV3_DipStick-V0.7.2.bin` from this fork's
[Releases](../../releases), then follow the F V3 steps in
[NANOVNA_F_V2/README.md](NANOVNA_F_V2/README.md#nanovna-f-v3-experimental-build): rename it to `update.bin`, hold the
middle key while switching on, copy it to the drive that appears, and switch off and on. The
bootloader is not touched, and the stock firmware goes back on the same way.

Calibrate after installing. Calibrations saved by V0.2 are not read.

## What is in V0.7

- **USB serial port** (ID 0483:5740) whenever DipStick is running. Commands: `version`, `capture`,
  `capture rle`, `key`, `touch`, `release`, `sweep`, `frequencies`, `data`, `scan`, `cal`. The
  full table is in [NANOVNA_F_V2/README.md](NANOVNA_F_V2/README.md).
- **From V0.6:** range to 6.3 GHz, MAX-type boards tuned in the synthesizers' own steps, 17 more
  bands (Wi-Fi, microwave, LTE, LF/MF), six calibration ranges, and the board check screen (hold
  the left key while switching on).

History is in [CHANGELOG-DT.md](CHANGELOG-DT.md).

## What has and has not been tested

| | On the one unit | Otherwise |
|---|---|---|
| Install, start, measure, calibrate (V0.6) | Yes | Emulator against the stock firmware, both board types |
| USB port, both captures, keys, scans | Yes | Emulator with a USB controller model, both board types |
| `touch` from the computer | Yes (V0.7.1) | Emulator, both board types |
| LMX-type boards, other screen types | No | Emulator only |
| Companion app | macOS, with the unit | 29 tests; type-checked for Windows and Linux |

The F V2, F V2 Rev.C and original NanoVNA-F images build byte for byte as upstream's do.

## Branches

- `main`: upstream's `main` plus everything above.
- `fv3-v0.7`, `fv3-v0.6`: the firmware changes alone, on top of upstream, for sending upstream.

## Building the firmware

    make -C NANOVNA_F_V2 V3=1

with the Arm GNU toolchain (`arm-none-eabi-gcc`) on the path. The image is
`NANOVNA_F_V2/build/NanoVNA-FV3_DipStick-V0.7.2.bin`.

Licence and credits are upstream's: see [README-DipStick.md](README-DipStick.md) and
[LICENSE](LICENSE).
