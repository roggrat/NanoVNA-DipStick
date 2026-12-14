//! A stand-in for the unit, for trying the program with nothing plugged in (`--demo`) and for the
//! tests. It answers the same commands in the same words.

use crate::protocol::{H, Link, W};
use std::collections::VecDeque;
use std::io;

const SCREEN: &[u8] = include_bytes!("../assets/demo_screen.rle");
const ROWS: i32 = 9; // the main menu's lines
const ROW0: i32 = 34;
const ROW_H: i32 = 54;

pub struct SimUnit {
    out: VecDeque<u8>,
    line: Vec<u8>,
    base: Vec<u16>,
    selected: i32,
    touch: Option<(i32, i32)>,
    old: bool,
}

impl SimUnit {
    pub fn new() -> Self {
        let mut base = Vec::with_capacity(W * H);
        for run in SCREEN.as_chunks::<3>().0 {
            let v = u16::from_be_bytes([run[0], run[1]]);
            base.extend(std::iter::repeat_n(v, run[2] as usize + 1));
        }
        assert_eq!(base.len(), W * H);
        Self { out: VecDeque::new(), line: Vec::new(), base, selected: 6, touch: None, old: false }
    }

    /// A build from before keys, touch and sweeps could be sent: `capture` and `version` only.
    #[cfg(test)]
    pub fn old_firmware() -> Self {
        Self { old: true, ..Self::new() }
    }

    /// Bytes already on their way when the program connects.
    #[cfg(test)]
    pub fn inject(&mut self, data: &[u8]) {
        self.out.extend(data);
    }

    fn say(&mut self, s: &str) {
        self.out.extend(s.as_bytes());
    }

    fn screen(&self) -> Vec<u16> {
        let mut fb = self.base.clone();
        let mut fill = |x0: i32, y0: i32, w: i32, h: i32, c: u16| {
            for y in y0.max(0)..(y0 + h).min(H as i32) {
                for x in x0.max(0)..(x0 + w).min(W as i32) {
                    fb[y as usize * W + x as usize] = c;
                }
            }
        };
        // a marker beside the line the keys have moved to
        fill(468, ROW0 + self.selected * ROW_H + 16, 8, 20, 0xFE80);
        if let Some((x, y)) = self.touch {
            fill(x - 14, y - 1, 29, 3, 0x07FF);
            fill(x - 1, y - 14, 3, 29, 0x07FF);
        }
        fb
    }

    fn run(&mut self, line: &str) {
        self.say(line);
        self.say("\r\n");
        let words: Vec<&str> = line.split(' ').filter(|w| !w.is_empty()).collect();
        let num = |i: usize| words.get(i).and_then(|w| w.parse::<u64>().ok());
        let known = !self.old || matches!(line, "capture" | "version");
        match words.first().copied().filter(|_| known) {
            Some("version") => self.say("DipStick NanoVNA-F V3 port V0.7 (simulated)\r\nSynthesizers: MAX type\r\nScreen ID: 00 80 00\r\nClock: 8831640A 02000000 0000030D\r\n"),
            Some("capture") => {
                let fb = self.screen();
                if words.len() > 1 {
                    let (mut last, mut run) = (fb[0], 0usize);
                    for &v in &fb {
                        if run > 0 && v == last && run < 256 {
                            run += 1;
                            continue;
                        }
                        if run > 0 {
                            self.out.extend([(last >> 8) as u8, last as u8, (run - 1) as u8]);
                        }
                        last = v;
                        run = 1;
                    }
                    self.out.extend([(last >> 8) as u8, last as u8, (run - 1) as u8]);
                } else {
                    self.out.extend(fb.iter().flat_map(|v| v.to_be_bytes()));
                }
            }
            Some("key") => match words.get(1).copied() {
                Some("l") => self.selected = (self.selected + 1).rem_euclid(ROWS),
                Some("r") => self.selected = (self.selected - 1).rem_euclid(ROWS),
                Some("m") => {}
                _ => self.say("key l|m|r [long]\r\n"),
            },
            Some("touch") => match (num(1), num(2)) {
                (Some(x), Some(y)) if x < W as u64 && y < H as u64 => {
                    self.touch = Some((x as i32, y as i32));
                    let row = (y as i32 - ROW0).div_euclid(ROW_H);
                    if (0..ROWS).contains(&row) {
                        self.selected = row;
                    }
                }
                _ => self.say("touch x y\r\n"),
            },
            Some("release") => {}
            Some("sweep") => self.say("144000000 148000000 101\r\n"),
            Some("frequencies") => {
                for i in 0..101u64 {
                    self.say(&format!("{}\r\n", 144_000_000 + 4_000_000 * i / 100));
                }
            }
            Some("data") => {
                for i in 0..101u64 {
                    let (re, im) = antenna((144_000_000 + 4_000_000 * i / 100) as f64);
                    self.say(&format!("{re:.6} {im:.6}\r\n"));
                }
            }
            Some("scan") => match (num(1), num(2), num(3)) {
                (Some(f0), Some(f1), Some(n)) if f0 >= 50_000 && f1 <= 6_300_000_000 && f0 <= f1 && (1..=1001).contains(&n) => {
                    for i in 0..n {
                        let f = if n > 1 { f0 + ((f1 - f0) as u128 * i as u128 / (n - 1) as u128) as u64 } else { f0 };
                        let (re, im) = antenna(f as f64);
                        self.say(&format!("{f} {re:.6} {im:.6}\r\n"));
                    }
                }
                _ => self.say("scan start stop points: 50000 to 6300000000 Hz, 1 to 1001 points\r\n"),
            },
            Some("cal") => self.say("applied 50000 1500000000 201\r\n"),
            _ if self.old => self.say("Commands: capture, version\r\n"),
            _ => self.say("Commands: version, capture [rle], key l|m|r [long], touch x y, release, sweep,\r\nfrequencies, data, scan start stop points, cal, lcdread row words\r\n"),
        }
        self.say("ch> ");
    }
}

/// A made-up dual-band antenna: tuned near 145 MHz and, less well, near 435 MHz.
fn antenna(f: f64) -> (f64, f64) {
    let branch = |f0: f64, r: f64, q: f64| -> (f64, f64) { (r, r * q * (f / f0 - f0 / f)) };
    // the two tuned circuits in parallel
    let (r1, x1) = branch(145.2e6, 46.0, 28.0);
    let (r2, x2) = branch(436.0e6, 68.0, 40.0);
    let inv = |r: f64, x: f64| { let d = r * r + x * x; (r / d, -x / d) };
    let (g1, b1) = inv(r1, x1);
    let (g2, b2) = inv(r2, x2);
    let (r, x) = inv(g1 + g2, b1 + b2);
    // reflection against 50 ohms
    let d = (r + 50.0) * (r + 50.0) + x * x;
    (((r - 50.0) * (r + 50.0) + x * x) / d, 100.0 * x / d)
}

impl Link for SimUnit {
    fn write_all(&mut self, data: &[u8]) -> io::Result<()> {
        for &c in data {
            if c == b'\r' || c == b'\n' {
                if !self.line.is_empty() {
                    let line = String::from_utf8_lossy(&std::mem::take(&mut self.line)).into_owned();
                    self.run(&line);
                }
            } else if self.line.len() < 39 {
                self.line.push(c);
            }
        }
        Ok(())
    }

    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.out.is_empty() {
            std::thread::sleep(std::time::Duration::from_millis(2));
            return Ok(0);
        }
        // in pieces of an awkward size, as a real port would
        let n = buf.len().min(self.out.len()).min(1021);
        for (b, v) in buf.iter_mut().zip(self.out.drain(..n)) {
            *b = v;
        }
        Ok(n)
    }
}
