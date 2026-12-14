//! A simulated NanoVNA-F V3 board that runs a real DipStick firmware file: the program's own
//! instructions on an emulated processor, drawing on a model of the screen. The keys are the
//! board's key pins, and when the firmware starts its USB port (V0.7 on) a scripted computer
//! enumerates it and the commands travel as USB packets, as they do with a real unit.
//!
//! What is modelled is what DipStick uses: clocks, timers, the screen, the keys, flash, the USB
//! device controller, and a receiver that always hears the same steady test signal. The
//! synthesizers and the radio are not simulated, so readings mean nothing.

use crate::cpu::{Bus, Cpu, FLASH, Fault, RAM, RAM_SIZE, Regs};
use crate::protocol::{H, Link, W};
use std::collections::HashMap;
use std::io;
use std::time::{Duration, Instant};

const BASE: u32 = 0x0801_0000; // where the bootloader puts the program
const STOP: u32 = 0x0800_0100; // an interrupt handler returns here
const PERIPHERALS: u32 = 0x4000_0000;
const PERIPHERALS_SIZE: usize = 0x3_0000;
const GPIO_A: u32 = 0x4001_0800;
const GPIO_B: u32 = 0x4001_0C00;
const GPIO_C: u32 = 0x4001_1000;
const GPIO_D: u32 = 0x4001_1400;
const GPIO_E: u32 = 0x4001_1800;
const USB: u32 = 0x4000_5C00;
const PMA: u32 = 0x4000_6000;
const USB_IRQ: u32 = 20;
const SAMPLES: u32 = 3000;

const CTR_RX: u32 = 0x8000;
const DTOG_RX: u32 = 0x4000;
const STAT_RX: u32 = 0x3000;
const SETUP: u32 = 0x0800;
const CTR_TX: u32 = 0x0080;
const DTOG_TX: u32 = 0x0040;
const STAT_TX: u32 = 0x0030;
const DIS: u32 = 0;
const STALL: u32 = 1;
const NAK: u32 = 2;

/// The firmware that comes with the program.
pub const BUILT_IN: &[u8] = include_bytes!("../assets/NanoVNA-FV3_DipStick-V0.7.3.bin");
pub const BUILT_IN_NAME: &str = "DipStick V0.7.3 (built in)";

pub const KEY_RIGHT: u32 = 1; // PC7
pub const KEY_MIDDLE: u32 = 2; // PC8
pub const KEY_LEFT: u32 = 4; // PC9

/// The touch panel's converter (XPT2046 type), on its three wires.
#[derive(Default)]
struct Touch {
    /// Where the finger is, in pixels of the picture.
    at: Option<(u16, u16)>,
    select: bool,
    clock: bool,
    data: bool,
    clocks: u32,
    command: u32,
    out: bool,
}

impl Touch {
    fn pins(&mut self, clock: Option<bool>, data: Option<bool>, idle: Option<bool>) {
        if let Some(idle) = idle {
            if self.select == idle {
                (self.clocks, self.command) = (0, 0);
            }
            self.select = !idle;
        }
        self.data = data.unwrap_or(self.data);
        let Some(clock) = clock else { return };
        let rising = clock && !self.clock;
        self.clock = clock;
        if !rising || !self.select {
            return;
        }
        if self.clocks < 8 {
            self.command = self.command << 1 | self.data as u32;
        } else {
            // twelve bits after one to wait, highest first
            let bit = 15u32.saturating_sub(self.clocks - 8);
            self.out = (self.reading() << 3) >> bit & 1 != 0;
        }
        self.clocks += 1;
    }

    fn reading(&self) -> u32 {
        let Some((x, y)) = self.at else { return if self.command >> 4 & 7 == 4 { 4095 } else { 0 } };
        match self.command >> 4 & 7 {
            5 => 250 + x as u32 * 3600 / W as u32,
            1 => 250 + y as u32 * 3600 / H as u32,
            3 => 1000,
            4 => 2000,
            _ => 0,
        }
    }
}

/// Everything outside the processor.
struct Board {
    /// What was last written to each register: the ones near the processor in a table, for speed.
    near: Vec<u32>,
    far: HashMap<u32, u32>,
    lmx: bool,
    keys: u32,
    /// Time, in tenths of a millisecond: it moves on when the firmware looks at a clock, so waiting
    /// takes little work, and a little with every instruction.
    time: u64,
    work: u64,
    touch: Touch,
    cvr: u32,
    dma_pos: u32,
    lcd_cmd: u32,
    lcd_reg: HashMap<u32, u32>,
    win: [i32; 4],
    cur: (i32, i32),
    rd_n: u32,
    fb: Vec<u16>,
    ep: [u32; 8],
    cntr: u32,
    istr: u32,
    daddr: u32,
    nvic: u32,
    usb_on: bool,
    erase: Option<u32>,
    fill: bool,
}

impl Board {
    fn ms(&self) -> u64 {
        self.time / 10
    }

    fn sh(&self, a: u32) -> u32 {
        match self.near.get(a.wrapping_sub(PERIPHERALS) as usize) {
            Some(v) => *v,
            None => self.far.get(&a).copied().unwrap_or(0),
        }
    }

    fn keep(&mut self, a: u32, v: u32) {
        match self.near.get_mut(a.wrapping_sub(PERIPHERALS) as usize) {
            Some(x) => *x = v,
            None => {
                self.far.insert(a, v);
            }
        }
    }

    fn window(&mut self) {
        let r = |a: u32| self.lcd_reg.get(&a).copied().unwrap_or(0) as i32;
        self.win = [r(0x2A00) << 8 | r(0x2A01), r(0x2A02) << 8 | r(0x2A03), r(0x2B00) << 8 | r(0x2B01), r(0x2B02) << 8 | r(0x2B03)];
        self.cur = (self.win[0], self.win[2]);
        self.rd_n = 0;
    }

    fn advance(&mut self) {
        self.cur.0 += 1;
        if self.cur.0 > self.win[1] {
            self.cur = (self.win[0], self.cur.1 + 1);
        }
    }

    fn pixel(&mut self) -> Option<&mut u16> {
        let (x, y) = self.cur;
        ((0..W as i32).contains(&x) && (0..H as i32).contains(&y)).then(|| &mut self.fb[y as usize * W + x as usize])
    }

    fn istr_now(&self) -> u32 {
        let mut v = self.istr & 0x7F00;
        if let Some(n) = (0..8).find(|&n| self.ep[n] & (CTR_RX | CTR_TX) != 0) {
            v |= 0x8000 | n as u32 | if self.ep[n] & CTR_RX != 0 { 0x10 } else { 0 };
        }
        v
    }

    fn irq(&self) -> bool {
        self.istr_now() & self.cntr & 0xFF00 != 0 && self.nvic >> USB_IRQ & 1 != 0
    }

    fn register(&mut self, a: u32) -> u32 {
        match a {
            0x4002_1000 => {
                // clock control: every oscillator asked for is ready at once
                let v = self.sh(a);
                (v & !(1 << 1 | 1 << 17 | 1 << 25)) | (v & 1) << 1 | (v >> 16 & 1) << 17 | (v >> 24 & 1) << 25
            }
            0x4002_1004 => {
                let v = self.sh(a);
                (v & !0xC) | (v & 3) << 2
            }
            0xE000_E010 => {
                self.time += 10;
                self.sh(a) | 1 << 16
            }
            0xE000_E018 => {
                self.cvr = (self.cvr + 168_000 - 997) % 168_000;
                self.cvr
            }
            0x4000_1024 => {
                self.time += 1;
                (self.time & 0xFFFF) as u32
            }
            0x4001_2408 | 0x4001_2808 => self.sh(a) & !0xC,
            0x4001_2400 | 0x4001_2800 => 2,
            0x4001_284C => 2400,
            0x4002_000C => {
                if self.sh(0x4002_0008) & 1 == 0 {
                    return self.sh(a);
                }
                self.dma_pos = (self.dma_pos + 37) % SAMPLES;
                SAMPLES - self.dma_pos
            }
            0x4002_204C => 0,
            0x6002_0000 => {
                if self.lcd_cmd == 0x2E00 {
                    // reading the picture back: a word to throw away, then two words a pixel
                    let n = self.rd_n;
                    self.rd_n += 1;
                    if n == 0 {
                        return 0;
                    }
                    let v = self.pixel().map_or(0, |p| *p) as u32;
                    let (r, g, b) = ((v >> 11) << 3, (v >> 5 & 63) << 2, (v & 31) << 3);
                    if n & 1 == 1 {
                        return r << 8 | g;
                    }
                    self.advance();
                    return b << 8;
                }
                // the screen's ID: 00 80 00
                if self.lcd_cmd == 0x0401 { 0x80 } else { 0 }
            }
            a if a == GPIO_B + 8 => (self.touch.out as u32) << 4,
            a if a == GPIO_C + 8 => (self.lmx as u32) << 12 | self.keys << 7,
            a if (GPIO_A..=GPIO_E).contains(&(a & !0x3FF)) && a & 0x3FF == 8 => 0,
            a if (USB..USB + 0x20).contains(&a) => self.ep[((a - USB) / 4) as usize],
            a if a == USB + 0x40 => self.cntr,
            a if a == USB + 0x44 => self.istr_now(),
            a if a == USB + 0x4C => self.daddr,
            0xE000_E100 => self.nvic,
            _ => self.sh(a),
        }
    }

    fn set_register(&mut self, a: u32, v: u32) {
        let (base, off) = (a & !0x3FF, a & 0x3FF);
        if (GPIO_A..=GPIO_E).contains(&base) && matches!(off, 0x0C | 0x10 | 0x14) {
            let (high, low) = match off {
                0x10 => (v & 0xFFFF, v >> 16 & !v),
                0x14 => (0, v & 0xFFFF),
                _ => (v & 0xFFFF, !v & 0xFFFF),
            };
            let pin = |n: u32| if high >> n & 1 != 0 { Some(true) } else if low >> n & 1 != 0 { Some(false) } else { None };
            if base == GPIO_B {
                self.touch.pins(pin(3), pin(5), None);
            } else if base == GPIO_D {
                self.touch.pins(None, None, pin(6));
            }
            return; // nothing listens on the others
        }
        match a {
            0x6002_0000 => {
                if self.lcd_cmd == 0x2C00 {
                    if let Some(p) = self.pixel() {
                        *p = v as u16;
                    }
                    self.advance();
                } else {
                    self.lcd_reg.insert(self.lcd_cmd, v & 0xFF);
                }
            }
            0x6000_0000 => {
                self.lcd_cmd = v;
                if v == 0x2C00 || v == 0x2E00 {
                    self.window();
                }
            }
            a if (USB..USB + 0x20).contains(&a) => {
                // endpoint registers: some bits are set as written, some clear on 0, some flip on 1
                let n = ((a - USB) / 4) as usize;
                let old = self.ep[n];
                self.ep[n] = (v & 0x070F) | (old & SETUP) | (old & v & (CTR_RX | CTR_TX)) | ((old ^ v) & (DTOG_RX | STAT_RX | DTOG_TX | STAT_TX));
            }
            a if a == USB + 0x40 => {
                self.cntr = v;
                if v & 1 != 0 {
                    self.ep = [0; 8];
                    self.istr = 0;
                    self.daddr = 0;
                }
                self.usb_on = v & 3 == 0;
            }
            a if a == USB + 0x44 => self.istr &= v | 0x801F,
            a if a == USB + 0x4C => self.daddr = v,
            0xE000_E100 => self.nvic |= v,
            0xE000_E180 => self.nvic &= !v,
            _ => {
                if a == 0x4002_2050 && v & 0x40 != 0 && v & 2 != 0 {
                    self.erase = Some(self.sh(0x4002_2054));
                }
                if a == 0x4002_0014 || a == 0x4002_0008 {
                    self.fill = true;
                }
                self.keep(a, v);
            }
        }
    }

    // ---- the packet memory the controller shares with the program
    fn pma(&self, off: u32) -> u32 {
        self.sh(PMA + 2 * off) & 0xFFFF
    }
    fn pma_bytes(&self, off: u32, n: usize) -> Vec<u8> {
        let mut b = Vec::with_capacity(n + 1);
        for i in (0..n as u32).step_by(2) {
            let w = self.pma(off + i);
            b.extend([w as u8, (w >> 8) as u8]);
        }
        b.truncate(n);
        b
    }
    fn pma_put(&mut self, off: u32, data: &[u8]) {
        for (i, pair) in data.chunks(2).enumerate() {
            let w = pair[0] as u32 | (*pair.get(1).unwrap_or(&0) as u32) << 8;
            self.keep(PMA + 2 * (off + 2 * i as u32), w);
        }
    }

    // ---- the bus, as the computer drives it
    fn host_ok(&self, addr: u32) -> bool {
        self.usb_on && self.daddr & 0x80 != 0 && self.daddr & 0x7F == addr
    }
    fn bus_reset(&mut self) -> bool {
        if !self.usb_on {
            return false;
        }
        self.ep = [0; 8];
        self.daddr = 0;
        self.istr |= 0x0400;
        true
    }
    fn tok_setup(&mut self, addr: u32, data: &[u8; 8]) -> bool {
        let e = self.ep[0];
        if !self.host_ok(addr) || e & 0x0600 != 0x0200 || e & CTR_RX != 0 || e >> 12 & 3 == DIS {
            return false;
        }
        self.pma_put(self.pma(4), data);
        let count = (self.pma(6) & 0xFC00) | 8;
        self.keep(PMA + 2 * 6, count);
        self.ep[0] = (e & 0x070F) | (e & CTR_TX) | CTR_RX | SETUP | DTOG_RX | DTOG_TX | NAK << 12 | NAK << 4;
        true
    }
    fn tok_in(&mut self, addr: u32, n: usize) -> In {
        let e = self.ep[n];
        if !self.host_ok(addr) || e & 15 != n as u32 {
            return In::Nothing;
        }
        match e >> 4 & 3 {
            DIS => return In::Nothing,
            STALL => return In::Stall,
            NAK => return In::Nak,
            _ if e & CTR_TX != 0 => return In::Nak,
            _ => {}
        }
        let n32 = n as u32;
        let data = self.pma_bytes(self.pma(8 * n32), (self.pma(8 * n32 + 2) & 0x3FF) as usize);
        let pid = e & DTOG_TX != 0;
        self.ep[n] = ((e & !STAT_TX) | NAK << 4 | CTR_TX) ^ DTOG_TX;
        In::Data(pid, data)
    }
    fn tok_out(&mut self, addr: u32, n: usize, pid: bool, data: &[u8]) -> Out {
        let e = self.ep[n];
        if !self.host_ok(addr) || e & 15 != n as u32 {
            return Out::Nothing;
        }
        match e >> 12 & 3 {
            DIS => return Out::Nothing,
            STALL => return Out::Stall,
            NAK => return Out::Nak,
            _ if e & CTR_RX != 0 => return Out::Nak,
            _ => {}
        }
        if pid != (e & DTOG_RX != 0) {
            return Out::Ack; // a repeat: acknowledged and thrown away
        }
        let n32 = n as u32;
        let room = self.pma(8 * n32 + 6);
        let size = if room & 0x8000 != 0 { (room >> 10 & 31) * 32 + 32 } else { (room >> 10 & 31) * 2 };
        if data.len() as u32 > size {
            return Out::Stall;
        }
        self.pma_put(self.pma(8 * n32 + 4), data);
        self.keep(PMA + 2 * (8 * n32 + 6), (room & 0xFC00) | data.len() as u32);
        self.ep[n] = ((e & !(STAT_RX | SETUP)) | NAK << 12 | CTR_RX) ^ DTOG_RX;
        Out::Ack
    }
}

#[derive(Debug, PartialEq)]
enum In {
    Nothing,
    Stall,
    Nak,
    Data(bool, Vec<u8>),
}

#[derive(Debug, PartialEq)]
enum Out {
    Nothing,
    Stall,
    Nak,
    Ack,
}

/// The addresses something answers at.
fn mapped(a: u32) -> bool {
    matches!(a, 0x4000_0000..0x4003_0000 | 0x6000_0000..0x6010_0000 | 0xA000_0000..0xA000_1000 | 0xE000_0000..0xE010_0000)
}

impl Bus for Board {
    fn read(&mut self, a: u32, size: u32) -> Option<u32> {
        mapped(a).then(|| self.register(a) & u32::MAX >> (32 - 8 * size))
    }
    fn write(&mut self, a: u32, _: u32, v: u32) -> Option<()> {
        mapped(a).then(|| self.set_register(a, v))
    }
}

/// How the simulated board is set up when it is switched on.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Setup {
    /// LMX2572 synthesizers instead of MAX2871.
    pub lmx: bool,
    /// Keys held while it starts (`KEY_LEFT` gives the board check screen).
    pub held: u32,
}

pub struct Emu {
    cpu: Cpu,
    board: Board,
    /// The registers of the program an interrupt handler has interrupted.
    in_isr: Option<Regs>,
    since_fill: u64,
    release_at: Option<u64>,
    touched_at: u64,
    lift_at: Option<u64>,
    addr: u32,
    tog_out: bool,
    tog_in: bool,
    enumerated: bool,
    base: (Instant, u64),
}

type R<T> = Result<T, String>;

impl Emu {
    pub fn new(firmware: &[u8], name: &str, setup: &Setup) -> R<Self> {
        if firmware.len() < 0x400 || firmware.len() > 0xF0000 {
            return Err(format!("{name} is not the size of a firmware file."));
        }
        let word = |i: usize| u32::from_le_bytes([firmware[i], firmware[i + 1], firmware[i + 2], firmware[i + 3]]);
        let (sp, reset) = (word(0), word(4));
        if !(0x2000_0000..=0x2004_0000).contains(&sp) || !(BASE..BASE + firmware.len() as u32).contains(&reset) || reset & 1 == 0 {
            return Err(format!("{name} does not look like a NanoVNA-F V3 firmware file: those start at address 08010000."));
        }
        let mut near = vec![0; PERIPHERALS_SIZE];
        near[0x2_1000] = 0x83; // the internal oscillator is running
        let board = Board {
            near,
            far: HashMap::new(),
            lmx: setup.lmx,
            keys: setup.held,
            time: 0,
            work: 0,
            touch: Touch::default(),
            cvr: 0,
            dma_pos: 0,
            lcd_cmd: 0,
            lcd_reg: HashMap::new(),
            win: [0, W as i32 - 1, 0, H as i32 - 1],
            cur: (0, 0),
            rd_n: 0,
            fb: vec![0; W * H],
            ep: [0; 8],
            cntr: 3,
            istr: 0,
            daddr: 0,
            nvic: 0,
            usb_on: false,
            erase: None,
            fill: false,
        };
        let mut cpu = Cpu::new();
        let at = (BASE - FLASH) as usize;
        cpu.flash[at..at + firmware.len()].copy_from_slice(firmware);
        cpu.regs.r[13] = sp;
        cpu.regs.r[15] = reset & !1;
        let mut emu = Emu {
            cpu,
            board,
            in_isr: None,
            since_fill: 0,
            touched_at: 0,
            lift_at: None,
            release_at: (setup.held != 0).then_some(2500),
            addr: 0,
            tog_out: false,
            tog_in: false,
            enumerated: false,
            base: (Instant::now(), 0),
        };
        // run until the USB port is started, or long enough to know there is none
        let mut left = 400_000_000u64;
        while left > 0 && emu.board.ms() < 1500 {
            let b = &emu.board;
            if b.usb_on && b.nvic >> USB_IRQ & 1 != 0 {
                break;
            }
            emu.run(100_000, 100_000)?;
            left -= 100_000;
        }
        if emu.board.usb_on {
            emu.run(300_000, 2000)?;
            emu.enumerated = emu.enumerate()?;
        }
        emu.base = (Instant::now(), emu.board.ms());
        Ok(emu)
    }

    /// A steady tone at the receiver, the same on every channel.
    fn fill_adc(&mut self) {
        let at = self.board.sh(0x4002_0014);
        let i = at.wrapping_sub(RAM) as usize;
        let Some(buffer) = self.cpu.ram.get_mut(i..(i + 2 * SAMPLES as usize).min(RAM_SIZE)) else { return };
        for (i, two) in buffer.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let v = 2048.0 + 1000.0 * (std::f64::consts::TAU * (i % 10) as f64 / 10.0 + 0.4).cos();
            *two = (v as u16).to_le_bytes();
        }
    }

    /// Let the firmware run for `n` instructions, looking for a USB interrupt every `slice`.
    fn run(&mut self, n: u64, slice: u64) -> R<()> {
        let mut done = 0;
        while done < n {
            if self.in_isr.is_none() && !self.cpu.regs.primask && self.board.irq() {
                self.in_isr = Some(self.cpu.regs);
                let vectors = self.board.sh(0xE000_ED08);
                let to = self.cpu.load(&mut self.board, vectors.wrapping_add(4 * (16 + USB_IRQ)), 4).unwrap_or(0);
                if to & 1 == 0 {
                    return Err("The firmware's interrupt table is not where it says.".into());
                }
                let g = &mut self.cpu.regs;
                g.r[13] = (g.r[13] - 64) & !7;
                g.r[14] = STOP | 1;
                g.r[15] = to & !1;
                g.it = 0;
            }
            let step = (n - done).min(slice);
            for _ in 0..step {
                self.cpu.step(&mut self.board).map_err(|f| self.stopped(f))?;
                if let Some(a) = self.board.erase.take()
                    && (0x0808_0000..0x0810_0000).contains(&a)
                {
                    let i = (a - FLASH) as usize & !0x7FF;
                    self.cpu.flash[i..i + 0x800].fill(0xFF);
                }
                if self.cpu.regs.r[15] == STOP {
                    self.cpu.regs = self.in_isr.take().ok_or("The firmware's main program ended.")?;
                    break;
                }
            }
            done += step;
            self.since_fill += step;
            let b = &mut self.board;
            b.work += step;
            b.time += b.work / 16_800;
            b.work %= 16_800;
            if self.release_at.is_some_and(|t| b.ms() >= t) {
                b.keys = 0;
                self.release_at = None;
            }
            if self.lift_at.is_some_and(|t| b.ms() >= t) {
                b.touch.at = None;
                self.lift_at = None;
            }
            if std::mem::take(&mut b.fill) || self.since_fill > 1_000_000 {
                self.since_fill = 0;
                self.fill_adc();
            }
        }
        Ok(())
    }

    fn stopped(&self, f: Fault) -> String {
        let at = self.cpu.regs.r[15];
        match f {
            Fault::Address(a) => format!("The firmware stopped at {at:08X}: it reached for address {a:08X}, which the simulated board does not have."),
            Fault::Instruction(i) => format!("The firmware stopped at {at:08X}: {i:X} is not an instruction of its processor."),
        }
    }

    // ---- the computer's side of the USB port
    fn settle(&mut self) -> R<()> {
        for _ in 0..400 {
            self.run(400, 400)?;
            if self.in_isr.is_none() && !self.board.irq() {
                return Ok(());
            }
        }
        Err("The firmware's USB interrupt never finished.".into())
    }

    fn data_in(&mut self, n: usize, tries: u32, step: u64) -> R<In> {
        for _ in 0..tries {
            match self.board.tok_in(self.addr, n) {
                In::Nak => self.run(step, step)?,
                In::Data(pid, d) => {
                    self.settle()?;
                    return Ok(In::Data(pid, d));
                }
                other => return Ok(other),
            }
        }
        Ok(In::Nak)
    }

    fn data_out(&mut self, n: usize, pid: bool, data: &[u8], tries: u32) -> R<Out> {
        for _ in 0..tries {
            match self.board.tok_out(self.addr, n, pid, data) {
                Out::Nak => self.run(1500, 1500)?,
                other => {
                    self.settle()?;
                    return Ok(other);
                }
            }
        }
        Ok(Out::Nak)
    }

    /// One control transfer. `None` when the unit refuses or does not answer.
    fn control(&mut self, kind: u8, request: u8, value: u16, index: u16, length: u16, data: &[u8]) -> R<Option<Vec<u8>>> {
        let mut pkt = [kind, request, 0, 0, 0, 0, 0, 0];
        pkt[2..4].copy_from_slice(&value.to_le_bytes());
        pkt[4..6].copy_from_slice(&index.to_le_bytes());
        pkt[6..8].copy_from_slice(&length.to_le_bytes());
        let mut taken = false;
        for _ in 0..200 {
            if self.board.tok_setup(self.addr, &pkt) {
                self.settle()?;
                taken = true;
                break;
            }
            self.run(2000, 2000)?;
        }
        if !taken {
            return Ok(None);
        }
        if kind & 0x80 != 0 {
            let mut got = Vec::new();
            while got.len() < length as usize {
                let In::Data(_, d) = self.data_in(0, 3000, 1500)? else { return Ok(None) };
                let short = d.len() < 64;
                got.extend(d);
                if short {
                    break;
                }
            }
            return Ok((self.data_out(0, true, &[], 3000)? == Out::Ack).then_some(got));
        }
        if length > 0 && self.data_out(0, true, data, 3000)? != Out::Ack {
            return Ok(None);
        }
        Ok(matches!(self.data_in(0, 3000, 1500)?, In::Data(..)).then(Vec::new))
    }

    fn reset_bus(&mut self) -> R<bool> {
        let ok = self.board.bus_reset();
        self.addr = 0;
        self.tog_out = false;
        self.tog_in = false;
        self.settle()?;
        Ok(ok)
    }

    /// What a computer does when the cable goes in. `false` if the unit is not a serial port.
    fn enumerate(&mut self) -> R<bool> {
        if !self.reset_bus()? {
            return Ok(false);
        }
        let Some(d) = self.control(0x80, 6, 0x0100, 0, 8, &[])? else { return Ok(false) };
        if d.len() != 8 || d[0] != 18 {
            return Ok(false);
        }
        self.reset_bus()?;
        if self.control(0x00, 5, 9, 0, 0, &[])?.is_none() {
            return Ok(false);
        }
        self.addr = 9;
        let steps: [(u8, u8, u16, u16, u16, &[u8]); 5] = [
            (0x80, 6, 0x0100, 0, 18, &[]),
            (0x80, 6, 0x0200, 0, 255, &[]),
            (0x00, 9, 1, 0, 0, &[]),
            (0x21, 0x20, 0, 0, 7, &[0x00, 0xC2, 0x01, 0x00, 0, 0, 8]),
            (0x21, 0x22, 3, 0, 0, &[]),
        ];
        for (kind, request, value, index, length, data) in steps {
            if self.control(kind, request, value, index, length, data)?.is_none() {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Keep the firmware's clock in step with the real one, without falling behind for good.
    fn keep_time(&mut self) -> R<()> {
        let started = Instant::now();
        let target = self.base.1 + self.base.0.elapsed().as_millis() as u64;
        while self.board.ms() < target && started.elapsed() < Duration::from_millis(30) {
            self.run(20_000, 2000)?;
        }
        if self.board.ms().abs_diff(target) > 50 {
            self.base = (Instant::now(), self.board.ms());
        }
        Ok(())
    }

    #[cfg(test)]
    pub fn screen(&self) -> &[u16] {
        &self.board.fb
    }
}

fn gone(e: String) -> io::Error {
    io::Error::other(e)
}

impl Link for Emu {
    fn write_all(&mut self, data: &[u8]) -> io::Result<()> {
        if !self.enumerated {
            return Ok(());
        }
        for chunk in data.chunks(64) {
            if self.data_out(1, self.tog_out, chunk, 20_000).map_err(gone)? != Out::Ack {
                return Err(gone("The simulated unit stopped taking data on its USB port.".into()));
            }
            self.tog_out = !self.tog_out;
        }
        Ok(())
    }

    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if !self.enumerated {
            self.keep_time().map_err(gone)?;
            std::thread::sleep(Duration::from_millis(2));
            return Ok(0);
        }
        let mut n = 0;
        while n + 64 <= buf.len() {
            match self.data_in(1, if n == 0 { 80 } else { 4 }, 600).map_err(gone)? {
                In::Data(pid, d) => {
                    if pid == self.tog_in {
                        self.tog_in = !self.tog_in;
                        buf[n..n + d.len()].copy_from_slice(&d);
                        n += d.len();
                    }
                }
                _ => break,
            }
        }
        Ok(n)
    }

    fn frame(&mut self) -> Option<io::Result<Vec<u16>>> {
        Some(self.keep_time().map(|()| self.board.fb.clone()).map_err(gone))
    }

    fn live(&self) -> bool {
        true
    }

    fn press(&mut self, key: char, long: bool) -> bool {
        let b = &mut self.board;
        b.keys = match key {
            'l' => KEY_LEFT,
            'r' => KEY_RIGHT,
            _ => KEY_MIDDLE,
        };
        self.release_at = Some(b.ms() + if long { 900 } else { 90 });
        true
    }

    fn finger(&mut self, at: Option<(u16, u16)>) -> bool {
        // a quick click still has to last long enough for the firmware to look twice
        let now = self.board.ms();
        match at {
            Some(_) => {
                self.board.touch.at = at;
                self.lift_at = None;
                self.touched_at = now;
            }
            None => self.lift_at = Some(now.max(self.touched_at + 150)),
        }
        true
    }

    fn commands(&self) -> bool {
        self.enumerated
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::Device;

    /// The built-in firmware, or another: `DIPSTICK_FIRMWARE=file.bin cargo test`.
    fn firmware() -> Vec<u8> {
        std::env::var_os("DIPSTICK_FIRMWARE").map_or_else(|| BUILT_IN.to_vec(), |p| std::fs::read(p).unwrap())
    }

    fn lit(emu: &Emu) -> usize {
        emu.screen().iter().filter(|&&v| v != 0).count()
    }

    #[test]
    fn a_file_that_is_not_firmware_is_refused() {
        assert!(Emu::new(&[0u8; 100], "x.bin", &Setup::default()).is_err());
        assert!(Emu::new(&[0xFFu8; 70_000], "x.bin", &Setup::default()).is_err());
    }

    #[test]
    fn real_firmware_draws_answers_and_takes_keys() {
        let fw = firmware();
        let emu = Emu::new(&fw, "test", &Setup::default()).unwrap();
        let usb = emu.commands();
        let mut dev = Device::new(Box::new(emu));
        if usb {
            let info = dev.version().unwrap();
            assert!(info.firmware.contains("DipStick"), "{info:?}");
            assert_eq!(info.synthesizers, "MAX type");
        }
        // a new board first asks for the touch calibration; any key skips it
        let watch = |dev: &mut Device, ms: u64| {
            let t = Instant::now();
            while t.elapsed() < Duration::from_millis(ms) {
                dev.capture().unwrap();
            }
            dev.capture().unwrap()
        };
        let asking = watch(&mut dev, 3000);
        dev.key('l', false).unwrap();
        let menu = watch(&mut dev, 2000);
        assert_ne!(asking, menu, "a key did not skip the touch calibration");
        assert!(menu.chunks(4).filter(|p| p[..3] != [0, 0, 0]).count() > 20_000, "no main menu");
        dev.key('l', false).unwrap();
        assert_ne!(menu, watch(&mut dev, 1000), "the left key changed nothing");
        if usb {
            assert_eq!(dev.scan(144_000_000, 148_000_000, 11).unwrap().len(), 11);
        }
    }

    #[test]
    fn touching_the_crosses_calibrates_the_panel_and_taps_work_after() {
        let mut emu = Emu::new(&firmware(), "test", &Setup::default()).unwrap();
        let wait = |emu: &mut Emu, ms: u64| {
            let until = emu.board.ms() + ms;
            while emu.board.ms() < until {
                emu.run(20_000, 2000).unwrap();
            }
        };
        let tap = |emu: &mut Emu, x, y| {
            emu.finger(Some((x, y)));
            emu.finger(None);
            wait(emu, 800);
        };
        wait(&mut emu, 4000); // past the start screen
        for (x, y) in [(60, 150), (420, 150), (60, 650)] {
            tap(&mut emu, x, y);
        }
        wait(&mut emu, 2000);
        let menu = emu.screen().to_vec();
        assert!(lit(&emu) > 20_000, "no main menu");
        tap(&mut emu, 200, 170); // the third line
        wait(&mut emu, 500);
        assert_ne!(menu, emu.screen(), "a tap on the menu did nothing");
        if let Some(out) = std::env::var_os("EMU_SHOTS") {
            let raw = |fb: &[u16]| fb.iter().flat_map(|v| v.to_be_bytes()).collect::<Vec<u8>>();
            std::fs::write(std::path::Path::new(&out).join("tap_before.raw"), raw(&menu)).unwrap();
            std::fs::write(std::path::Path::new(&out).join("tap_after.raw"), raw(emu.screen())).unwrap();
        }
    }

    #[test]
    fn the_left_key_at_power_on_gives_the_board_check() {
        let fw = firmware();
        let mut plain = Emu::new(&fw, "test", &Setup::default()).unwrap();
        let mut check = Emu::new(&fw, "test", &Setup { lmx: true, held: KEY_LEFT }).unwrap();
        for _ in 0..300 {
            plain.run(100_000, 2000).unwrap();
            check.run(100_000, 2000).unwrap();
        }
        assert!(lit(&check) > 5_000);
        assert_ne!(plain.screen(), check.screen());
    }

    #[test]
    fn keys_from_the_computer_work_on_the_board_check() {
        let emu = Emu::new(&firmware(), "test", &Setup { lmx: false, held: KEY_LEFT }).unwrap();
        if !emu.commands() {
            return;
        }
        let mut dev = Device::new(Box::new(emu));
        let watch = |dev: &mut Device| {
            let t = Instant::now();
            while t.elapsed() < Duration::from_millis(2500) {
                dev.capture().unwrap();
            }
            dev.capture().unwrap()
        };
        let pixels = |a: &[u8], b: &[u8]| a.chunks(4).zip(b.chunks(4)).filter(|(a, b)| a != b).count();
        let check = watch(&mut dev);
        for key in ['l', 'r'] {
            dev.text(&format!("key {key}")).unwrap(); // the command a real unit gets; key() would work the simulated pins
            assert!(pixels(&check, &watch(&mut dev)) < 2000, "the {key} key left the board check");
        }
        dev.text("key m").unwrap();
        assert!(pixels(&check, &watch(&mut dev)) > 5000, "the middle key did not leave the board check");
    }

    /// Writes what the simulated board draws, for a look: `EMU_SHOTS=folder`.
    #[test]
    fn pictures() {
        let Some(out) = std::env::var_os("EMU_SHOTS") else { return };
        let fw = firmware();
        for (name, setup) in [("menu", Setup::default()), ("check_max", Setup { lmx: false, held: KEY_LEFT }), ("check_lmx", Setup { lmx: true, held: KEY_LEFT })] {
            let t = Instant::now();
            let mut emu = Emu::new(&fw, "test", &setup).unwrap();
            eprintln!("{name}: started in {:?}, board time {} ms, usb {}", t.elapsed(), emu.board.ms(), emu.enumerated);
            let (t, ms) = (Instant::now(), emu.board.ms());
            while t.elapsed() < Duration::from_secs(5) {
                emu.run(100_000, 2000).unwrap();
            }
            eprintln!("{name}: 5 s of work moved the board {} ms; {} pixels lit", emu.board.ms() - ms, lit(&emu));
            let raw: Vec<u8> = emu.screen().iter().flat_map(|v| v.to_be_bytes()).collect();
            std::fs::write(std::path::Path::new(&out).join(format!("{name}.raw")), raw).unwrap();
        }
    }
}
