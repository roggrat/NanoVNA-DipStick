//! An ARM Cortex-M3: the integer instructions of the ARMv7-M architecture, interpreted one at a
//! time. Enough to run a firmware file; no cycle counts, no fault handlers, no debug unit.
//! Interrupts are taken by the caller, which saves and restores the registers.

pub const FLASH: u32 = 0x0800_0000;
pub const FLASH_SIZE: usize = 0x10_0000;
pub const RAM: u32 = 0x2000_0000;
pub const RAM_SIZE: usize = 0x4_0000;

/// Everything on the bus that is not memory. Aligned accesses only; `size` is 1, 2 or 4.
pub trait Bus {
    fn read(&mut self, addr: u32, size: u32) -> Option<u32>;
    fn write(&mut self, addr: u32, size: u32, value: u32) -> Option<()>;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fault {
    /// Nothing answers at this address.
    Address(u32),
    /// Not an instruction this processor has.
    Instruction(u32),
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Regs {
    pub r: [u32; 16],
    pub n: bool,
    pub z: bool,
    pub c: bool,
    pub v: bool,
    pub q: bool,
    /// What is left of an IT block: condition in the top four bits, as the processor keeps it.
    pub it: u8,
    pub primask: bool,
    pub basepri: u32,
}

pub struct Cpu {
    pub regs: Regs,
    pub flash: Vec<u8>,
    pub ram: Vec<u8>,
}

type F<T> = Result<T, Fault>;

const SP: usize = 13;
const LR: usize = 14;
const PC: usize = 15;

fn sext(v: u32, bits: u32) -> u32 {
    ((v << (32 - bits)) as i32 >> (32 - bits)) as u32
}

fn add_carry(a: u32, b: u32, c: bool) -> (u32, bool, bool) {
    let wide = a as u64 + b as u64 + c as u64;
    let r = wide as u32;
    (r, wide >> 32 != 0, (a ^ r) & (b ^ r) & 0x8000_0000 != 0)
}

/// Shift by an amount already worked out (0 leaves value and carry alone; more than 31 is allowed).
fn shift(kind: u32, v: u32, n: u32, c: bool) -> (u32, bool) {
    if n == 0 {
        return (v, c);
    }
    match kind {
        0 => match n {
            1..=31 => (v << n, v >> (32 - n) & 1 != 0),
            32 => (0, v & 1 != 0),
            _ => (0, false),
        },
        1 => match n {
            1..=31 => (v >> n, v >> (n - 1) & 1 != 0),
            32 => (0, v >> 31 != 0),
            _ => (0, false),
        },
        2 => {
            if n < 32 {
                ((v as i32 >> n) as u32, v >> (n - 1) & 1 != 0)
            } else {
                ((v as i32 >> 31) as u32, v >> 31 != 0)
            }
        }
        _ => {
            let r = v.rotate_right(n & 31);
            (r, r >> 31 != 0)
        }
    }
}

/// A shift written in an instruction, where 0 stands for 32 or for rotate through carry.
fn shift_imm(kind: u32, v: u32, n: u32, c: bool) -> (u32, bool) {
    match (kind, n) {
        (1 | 2, 0) => shift(kind, v, 32, c),
        (3, 0) => (v >> 1 | (c as u32) << 31, v & 1 != 0),
        _ => shift(kind, v, n, c),
    }
}

/// The 12-bit constants of the 32-bit instructions.
fn expand_imm(imm12: u32, c: bool) -> (u32, bool) {
    let b = imm12 & 0xFF;
    if imm12 >> 10 == 0 {
        let v = match imm12 >> 8 & 3 {
            0 => b,
            1 => b << 16 | b,
            2 => b << 24 | b << 8,
            _ => b * 0x0101_0101,
        };
        (v, c)
    } else {
        let v = (0x80 | imm12 & 0x7F).rotate_right(imm12 >> 7);
        (v, v >> 31 != 0)
    }
}

impl Cpu {
    pub fn new() -> Self {
        Self { regs: Regs::default(), flash: vec![0xFF; FLASH_SIZE], ram: vec![0; RAM_SIZE] }
    }

    fn memory(&mut self, a: u32, size: usize) -> Option<&mut [u8]> {
        let ram = a.wrapping_sub(RAM) as usize;
        if ram < RAM_SIZE {
            return self.ram.get_mut(ram..ram + size);
        }
        let flash = a.wrapping_sub(FLASH) as usize;
        if flash < FLASH_SIZE { self.flash.get_mut(flash..flash + size) } else { None }
    }

    pub fn load(&mut self, bus: &mut impl Bus, a: u32, size: u32) -> F<u32> {
        if let Some(m) = self.memory(a, size as usize) {
            return Ok(match size {
                1 => m[0] as u32,
                2 => u16::from_le_bytes([m[0], m[1]]) as u32,
                _ => u32::from_le_bytes([m[0], m[1], m[2], m[3]]),
            });
        }
        if a & (size - 1) != 0 {
            return Err(Fault::Address(a));
        }
        bus.read(a, size).ok_or(Fault::Address(a))
    }

    pub fn store(&mut self, bus: &mut impl Bus, a: u32, size: u32, v: u32) -> F<()> {
        if let Some(m) = self.memory(a, size as usize) {
            m.copy_from_slice(&v.to_le_bytes()[..size as usize]);
            return Ok(());
        }
        if a & (size - 1) != 0 {
            return Err(Fault::Address(a));
        }
        bus.write(a, size, v).ok_or(Fault::Address(a))
    }

    fn fetch(&mut self, a: u32) -> F<u32> {
        match self.memory(a, 2) {
            Some(m) => Ok(u16::from_le_bytes([m[0], m[1]]) as u32),
            None => Err(Fault::Address(a)),
        }
    }

    fn condition(&self, cond: u32) -> bool {
        let g = &self.regs;
        let yes = match cond >> 1 {
            0 => g.z,
            1 => g.c,
            2 => g.n,
            3 => g.v,
            4 => g.c && !g.z,
            5 => g.n == g.v,
            6 => g.n == g.v && !g.z,
            _ => return true,
        };
        yes != (cond & 1 != 0)
    }

    fn nz(&mut self, v: u32) {
        self.regs.n = v >> 31 != 0;
        self.regs.z = v == 0;
    }

    fn adc(&mut self, a: u32, b: u32, c: bool, flags: bool) -> u32 {
        let (r, carry, over) = add_carry(a, b, c);
        if flags {
            self.nz(r);
            self.regs.c = carry;
            self.regs.v = over;
        }
        r
    }

    fn logic(&mut self, r: u32, carry: bool, flags: bool) -> u32 {
        if flags {
            self.nz(r);
            self.regs.c = carry;
        }
        r
    }

    /// A branch to an address with the Thumb bit in it.
    fn jump(&mut self, a: u32) -> F<()> {
        if a & 1 == 0 {
            return Err(Fault::Address(a));
        }
        self.regs.r[PC] = a & !1;
        Ok(())
    }

    /// Put a loaded or computed value in a register; into the PC it is a branch.
    fn set(&mut self, d: usize, v: u32) -> F<()> {
        match d {
            PC => return self.jump(v),
            SP => self.regs.r[SP] = v & !3,
            _ => self.regs.r[d] = v,
        }
        Ok(())
    }

    /// Run one instruction.
    pub fn step(&mut self, bus: &mut impl Bus) -> F<()> {
        let at = self.regs.r[PC];
        let op = self.fetch(at)?;
        let wide = op >> 11 >= 0b11101;
        let it = self.regs.it;
        let in_it = it & 0xF != 0;
        if in_it {
            self.regs.it = if it & 7 == 0 { 0 } else { (it & 0xE0) | (it << 1 & 0x1F) };
        }
        let next = at.wrapping_add(if wide { 4 } else { 2 });
        self.regs.r[PC] = next;
        if in_it && !self.condition((it >> 4) as u32) {
            return Ok(());
        }
        let result = if wide {
            let low = self.fetch(at.wrapping_add(2))?;
            self.wide(bus, at, op, low)
        } else {
            self.narrow(bus, at, op, !in_it)
        };
        if result.is_err() {
            self.regs.r[PC] = at;
        }
        result
    }

    /// A register as an operand: the PC reads as this instruction's address plus 4.
    fn get(&self, at: u32, r: usize) -> u32 {
        if r == PC { at.wrapping_add(4) } else { self.regs.r[r] }
    }

    /// The sixteen data operations shared by the 32-bit encodings. `None` for a hole in the table.
    fn data(&mut self, op: u32, n: usize, d: usize, a: u32, b: u32, carry: bool, s: bool) -> Option<()> {
        let c = self.regs.c;
        let none = n == PC; // no first operand: move instead of or
        let test = d == PC && s; // result thrown away: test instead of and
        let v = match op {
            0 => self.logic(a & b, carry, s),
            1 => self.logic(a & !b, carry, s),
            2 => self.logic(if none { b } else { a | b }, carry, s),
            3 => self.logic(if none { !b } else { a | !b }, carry, s),
            4 => self.logic(a ^ b, carry, s),
            8 => self.adc(a, b, false, s),
            10 => self.adc(a, b, c, s),
            11 => self.adc(a, !b, c, s),
            13 => self.adc(a, !b, true, s),
            14 => self.adc(!a, b, true, s),
            _ => return None,
        };
        if test && matches!(op, 0 | 4 | 8 | 13) {
            return Some(());
        }
        if d == PC {
            return None;
        }
        self.regs.r[d] = if d == SP { v & !3 } else { v };
        Some(())
    }

    fn narrow(&mut self, bus: &mut impl Bus, at: u32, op: u32, s: bool) -> F<()> {
        let lo = |shift: u32| (op >> shift & 7) as usize;
        let imm5 = op >> 6 & 31;
        let (d, n, m) = (lo(0), lo(3), lo(6));
        let bad = Err(Fault::Instruction(op));
        match op >> 11 {
            // shifts by a constant
            0..=2 => {
                let (v, c) = shift_imm(op >> 11, self.regs.r[n], imm5, self.regs.c);
                self.regs.r[d] = self.logic(v, c, s);
            }
            3 => {
                let b = if op >> 10 & 1 != 0 { m as u32 } else { self.regs.r[m] };
                let a = self.regs.r[n];
                self.regs.r[d] = if op >> 9 & 1 != 0 { self.adc(a, !b, true, s) } else { self.adc(a, b, false, s) };
            }
            4 => {
                let c = self.regs.c;
                self.regs.r[lo(8)] = self.logic(op & 0xFF, c, s);
            }
            5 => {
                self.adc(self.regs.r[lo(8)], !(op & 0xFF), true, true);
            }
            6 => self.regs.r[lo(8)] = self.adc(self.regs.r[lo(8)], op & 0xFF, false, s),
            7 => self.regs.r[lo(8)] = self.adc(self.regs.r[lo(8)], !(op & 0xFF), true, s),
            8 if op >> 10 & 1 == 0 => {
                // register to register
                let (a, b, c) = (self.regs.r[d], self.regs.r[n], self.regs.c);
                let by = |kind| shift(kind, a, b & 0xFF, c);
                match op >> 6 & 15 {
                    0 => self.regs.r[d] = self.logic(a & b, c, s),
                    1 => self.regs.r[d] = self.logic(a ^ b, c, s),
                    k @ (2..=4 | 7) => {
                        let (v, c) = by(if k == 7 { 3 } else { k - 2 });
                        self.regs.r[d] = self.logic(v, c, s);
                    }
                    5 => self.regs.r[d] = self.adc(a, b, c, s),
                    6 => self.regs.r[d] = self.adc(a, !b, c, s),
                    8 => {
                        self.logic(a & b, c, true);
                    }
                    9 => self.regs.r[d] = self.adc(!b, 0, true, s),
                    10 => {
                        self.adc(a, !b, true, true);
                    }
                    11 => {
                        self.adc(a, b, false, true);
                    }
                    12 => self.regs.r[d] = self.logic(a | b, c, s),
                    13 => {
                        let v = a.wrapping_mul(b);
                        self.regs.r[d] = self.logic(v, c, s);
                    }
                    14 => self.regs.r[d] = self.logic(a & !b, c, s),
                    _ => self.regs.r[d] = self.logic(!b, c, s),
                }
            }
            8 => {
                // any register: add, compare, move, branch
                let m = (op >> 3 & 15) as usize;
                let d = (op & 7 | op >> 4 & 8) as usize;
                let b = self.get(at, m);
                match op >> 8 & 3 {
                    0 => {
                        let v = self.get(at, d).wrapping_add(b);
                        return self.set(d, if d == PC { v | 1 } else { v });
                    }
                    1 => {
                        self.adc(self.get(at, d), !b, true, true);
                    }
                    2 => return self.set(d, if d == PC { b | 1 } else { b }),
                    _ => {
                        if op & 0x80 != 0 {
                            self.regs.r[LR] = at.wrapping_add(2) | 1;
                        }
                        return self.jump(b);
                    }
                }
            }
            9 => {
                let a = (at.wrapping_add(4) & !3).wrapping_add((op & 0xFF) * 4);
                self.regs.r[lo(8)] = self.load(bus, a, 4)?;
            }
            10 | 11 => {
                let a = self.regs.r[n].wrapping_add(self.regs.r[m]);
                match op >> 9 & 7 {
                    0 => self.store(bus, a, 4, self.regs.r[d])?,
                    1 => self.store(bus, a, 2, self.regs.r[d])?,
                    2 => self.store(bus, a, 1, self.regs.r[d])?,
                    3 => self.regs.r[d] = sext(self.load(bus, a, 1)?, 8),
                    4 => self.regs.r[d] = self.load(bus, a, 4)?,
                    5 => self.regs.r[d] = self.load(bus, a, 2)?,
                    6 => self.regs.r[d] = self.load(bus, a, 1)?,
                    _ => self.regs.r[d] = sext(self.load(bus, a, 2)?, 16),
                }
            }
            k @ 12..=17 => {
                let size = [4, 1, 2][(k - 12) as usize / 2];
                let a = self.regs.r[n].wrapping_add(imm5 * size);
                if k & 1 == 0 {
                    self.store(bus, a, size, self.regs.r[d])?;
                } else {
                    self.regs.r[d] = self.load(bus, a, size)?;
                }
            }
            18 => self.store(bus, self.regs.r[SP].wrapping_add((op & 0xFF) * 4), 4, self.regs.r[lo(8)])?,
            19 => self.regs.r[lo(8)] = self.load(bus, self.regs.r[SP].wrapping_add((op & 0xFF) * 4), 4)?,
            20 => self.regs.r[lo(8)] = (at.wrapping_add(4) & !3).wrapping_add((op & 0xFF) * 4),
            21 => self.regs.r[lo(8)] = self.regs.r[SP].wrapping_add((op & 0xFF) * 4),
            22 | 23 => return self.misc(bus, at, op),
            24 | 25 => {
                // store or load several, stepping up
                let n = lo(8);
                let load = op >> 11 & 1 != 0;
                let a = self.regs.r[n];
                let end = a.wrapping_add(4 * (op & 0xFF).count_ones());
                self.several(bus, a, op & 0xFF, load)?;
                if !load || op >> n & 1 == 0 {
                    self.regs.r[n] = end;
                }
            }
            26 | 27 => {
                let cond = op >> 8 & 15;
                if cond >= 14 {
                    return bad;
                }
                if self.condition(cond) {
                    self.regs.r[PC] = at.wrapping_add(4).wrapping_add(sext(op & 0xFF, 8) << 1);
                }
            }
            28 => self.regs.r[PC] = at.wrapping_add(4).wrapping_add(sext(op & 0x7FF, 11) << 1),
            _ => return bad,
        }
        Ok(())
    }

    fn misc(&mut self, bus: &mut impl Bus, at: u32, op: u32) -> F<()> {
        let (d, m) = ((op & 7) as usize, (op >> 3 & 7) as usize);
        let v = self.regs.r[m];
        match op >> 8 & 15 {
            0 => {
                let k = (op & 0x7F) * 4;
                let sp = self.regs.r[SP];
                self.regs.r[SP] = if op & 0x80 != 0 { sp.wrapping_sub(k) } else { sp.wrapping_add(k) };
            }
            1 | 3 | 9 | 11 => {
                if (self.regs.r[d] == 0) != (op >> 11 & 1 != 0) {
                    self.regs.r[PC] = at.wrapping_add(4).wrapping_add((op >> 9 & 1) << 6 | (op >> 3 & 31) << 1);
                }
            }
            2 => {
                self.regs.r[d] = match op >> 6 & 3 {
                    0 => sext(v, 16),
                    1 => sext(v, 8),
                    2 => v & 0xFFFF,
                    _ => v & 0xFF,
                }
            }
            4 | 5 => {
                let list = op & 0xFF | (op >> 8 & 1) << 14;
                let a = self.regs.r[SP].wrapping_sub(4 * list.count_ones());
                self.several(bus, a, list, false)?;
                self.regs.r[SP] = a;
            }
            12 | 13 => {
                let list = op & 0xFF | (op >> 8 & 1) << 15;
                let a = self.regs.r[SP];
                self.regs.r[SP] = a.wrapping_add(4 * list.count_ones());
                self.several(bus, a, list, true)?;
            }
            6 if op & 0xE0 == 0x60 => {
                if op & 2 != 0 {
                    self.regs.primask = op & 0x10 != 0;
                }
            }
            10 => {
                self.regs.r[d] = match op >> 6 & 3 {
                    0 => v.swap_bytes(),
                    1 => v.swap_bytes().rotate_right(16),
                    3 => sext((v as u16).swap_bytes() as u32, 16),
                    _ => return Err(Fault::Instruction(op)),
                }
            }
            15 => {
                if op & 15 != 0 {
                    self.regs.it = op as u8; // the next one to four instructions are conditional
                }
            }
            _ => return Err(Fault::Instruction(op)),
        }
        Ok(())
    }

    fn several(&mut self, bus: &mut impl Bus, mut a: u32, list: u32, load: bool) -> F<()> {
        let mut to = None;
        for r in (0..16).filter(|r| list >> r & 1 != 0) {
            if load {
                let v = self.load(bus, a, 4)?;
                if r == PC { to = Some(v) } else { self.regs.r[r] = v }
            } else {
                self.store(bus, a, 4, self.regs.r[r])?;
            }
            a = a.wrapping_add(4);
        }
        to.map_or(Ok(()), |v| self.jump(v))
    }

    fn wide(&mut self, bus: &mut impl Bus, at: u32, hi: u32, lo: u32) -> F<()> {
        let bad = Err(Fault::Instruction(hi << 16 | lo));
        let (n, t, d, m) = ((hi & 15) as usize, (lo >> 12) as usize, (lo >> 8 & 15) as usize, (lo & 15) as usize);
        let s = hi >> 4 & 1 != 0;
        match hi >> 9 & 0b1111 {
            // E8xx, E9xx
            0b0100 => {
                if hi >> 6 & 1 == 0 {
                    return self.wide_several(bus, hi, lo);
                }
                return self.pairs(bus, at, hi, lo);
            }
            // EAxx, EBxx: two registers, the second shifted
            0b0101 => {
                let k = lo >> 10 & 0x1C | lo >> 6 & 3;
                let (b, carry) = shift_imm(lo >> 4 & 3, self.get(at, m), k, self.regs.c);
                let a = self.get(at, n);
                if self.data(hi >> 5 & 15, n, d, a, b, carry, s).is_none() {
                    return bad;
                }
            }
            0b1000..=0b1011 if lo >> 15 == 0 => {
                let imm12 = (hi >> 10 & 1) << 11 | (lo >> 12 & 7) << 8 | lo & 0xFF;
                if hi >> 9 & 1 == 0 {
                    // a constant as the second operand
                    let (b, carry) = expand_imm(imm12, self.regs.c);
                    let a = self.get(at, n);
                    if self.data(hi >> 5 & 15, n, d, a, b, carry, s).is_none() {
                        return bad;
                    }
                    return Ok(());
                }
                let a = if n == PC { at.wrapping_add(4) & !3 } else { self.regs.r[n] };
                let imm16 = (hi & 15) << 12 | imm12;
                let lsb = lo >> 10 & 0x1C | lo >> 6 & 3;
                let w = lo & 31;
                let v = match hi >> 4 & 31 {
                    0 => a.wrapping_add(imm12),
                    4 => imm16,
                    10 => a.wrapping_sub(imm12),
                    12 => self.regs.r[d] & 0xFFFF | imm16 << 16,
                    20 | 28 => {
                        if lsb + w > 31 {
                            return bad;
                        }
                        let x = self.regs.r[n] >> lsb;
                        if hi >> 7 & 1 == 0 { sext(x, w + 1) } else { x & (u32::MAX >> (31 - w)) }
                    }
                    22 => {
                        if w < lsb {
                            return bad;
                        }
                        let mask = (u32::MAX >> (31 - (w - lsb))) << lsb;
                        let from = if n == PC { 0 } else { self.regs.r[n] };
                        self.regs.r[d] & !mask | from << lsb & mask
                    }
                    k @ (16 | 18 | 24 | 26) => {
                        // limit to so many bits
                        let (x, _) = shift_imm((k >> 1 & 1) * 2, self.regs.r[n], lsb, false);
                        let x = x as i32 as i64;
                        let (low, high) = if k < 24 { (-(1i64 << w), (1i64 << w) - 1) } else { (0, (1i64 << w) - 1) };
                        let y = x.clamp(low, high);
                        self.regs.q |= x != y;
                        y as u32
                    }
                    _ => return bad,
                };
                self.regs.r[d] = if d == SP { v & !3 } else { v };
            }
            0b1000..=0b1011 => return self.branches(at, hi, lo),
            // F8xx, F9xx: one load or store
            0b1100 => return self.single(bus, at, hi, lo),
            0b1101 => {
                let (a, b) = (self.regs.r[n], self.regs.r[m]);
                match hi >> 7 & 3 {
                    // FAxx
                    0 if lo & 0xF0 == 0 => {
                        let (v, c) = shift(hi >> 5 & 3, a, b & 0xFF, self.regs.c);
                        self.regs.r[d] = self.logic(v, c, s);
                    }
                    0 if lo & 0x80 != 0 => {
                        let x = b.rotate_right(8 * (lo >> 4 & 3));
                        let x = match hi >> 4 & 7 {
                            0 => sext(x, 16),
                            1 => x & 0xFFFF,
                            4 => sext(x, 8),
                            5 => x & 0xFF,
                            _ => return bad,
                        };
                        self.regs.r[d] = if n == PC { x } else { a.wrapping_add(x) };
                    }
                    1 => {
                        self.regs.r[d] = match (hi >> 4 & 7, lo >> 4 & 15) {
                            (1, 8) => b.swap_bytes(),
                            (1, 9) => b.swap_bytes().rotate_right(16),
                            (1, 10) => b.reverse_bits(),
                            (1, 11) => sext((b as u16).swap_bytes() as u32, 16),
                            (3, 8) => b.leading_zeros(),
                            _ => return bad,
                        }
                    }
                    // FB0x: multiply
                    2 if hi >> 4 & 7 == 0 => {
                        let p = a.wrapping_mul(b);
                        self.regs.r[d] = match lo >> 4 & 15 {
                            0 if t == PC => p,
                            0 => self.regs.r[t].wrapping_add(p),
                            1 => self.regs.r[t].wrapping_sub(p),
                            _ => return bad,
                        }
                    }
                    // FB8x on: long multiply, divide
                    3 => {
                        let signed = (a as i32 as i64).wrapping_mul(b as i32 as i64) as u64;
                        let plain = a as u64 * b as u64;
                        let so_far = (self.regs.r[d] as u64) << 32 | self.regs.r[t] as u64;
                        let v = match (hi >> 4 & 7, lo >> 4 & 15) {
                            (0, 0) => signed,
                            (2, 0) => plain,
                            (4, 0) => so_far.wrapping_add(signed),
                            (6, 0) => so_far.wrapping_add(plain),
                            (1, 15) => {
                                self.regs.r[d] = if b == 0 { 0 } else { (a as i32).wrapping_div(b as i32) as u32 };
                                return Ok(());
                            }
                            (3, 15) => {
                                self.regs.r[d] = a.checked_div(b).unwrap_or(0);
                                return Ok(());
                            }
                            _ => return bad,
                        };
                        self.regs.r[t] = v as u32;
                        self.regs.r[d] = (v >> 32) as u32;
                    }
                    _ => return bad,
                }
            }
            _ => return bad,
        }
        Ok(())
    }

    fn wide_several(&mut self, bus: &mut impl Bus, hi: u32, lo: u32) -> F<()> {
        let n = (hi & 15) as usize;
        let size = 4 * lo.count_ones();
        let base = self.regs.r[n];
        let (from, end) = match hi >> 7 & 3 {
            1 => (base, base.wrapping_add(size)),
            2 => (base.wrapping_sub(size), base.wrapping_sub(size)),
            _ => return Err(Fault::Instruction(hi << 16 | lo)),
        };
        let load = hi >> 4 & 1 != 0;
        self.several(bus, from, lo, load)?;
        if hi >> 5 & 1 != 0 {
            self.regs.r[n] = end;
        }
        Ok(())
    }

    /// Two words at once, the exclusive ones, and table branches.
    fn pairs(&mut self, bus: &mut impl Bus, at: u32, hi: u32, lo: u32) -> F<()> {
        let (n, t, t2) = ((hi & 15) as usize, (lo >> 12) as usize, (lo >> 8 & 15) as usize);
        let load = hi >> 4 & 1 != 0;
        let k = (lo & 0xFF) * 4;
        let (index, add, back) = (hi >> 8 & 1 != 0, hi >> 7 & 1 != 0, hi >> 5 & 1 != 0);
        let base = if n == PC { at.wrapping_add(4) & !3 } else { self.regs.r[n] };
        if index || back {
            let moved = if add { base.wrapping_add(k) } else { base.wrapping_sub(k) };
            let a = if index { moved } else { base };
            if load {
                let (x, y) = (self.load(bus, a, 4)?, self.load(bus, a.wrapping_add(4), 4)?);
                self.regs.r[t] = x;
                self.regs.r[t2] = y;
            } else {
                self.store(bus, a, 4, self.regs.r[t])?;
                self.store(bus, a.wrapping_add(4), 4, self.regs.r[t2])?;
            }
            if back {
                self.set(n, moved)?;
            }
            return Ok(());
        }
        if !add {
            // exclusive, word: nothing here can break the reservation, so a store always succeeds
            let a = base.wrapping_add(k);
            if load {
                self.regs.r[t] = self.load(bus, a, 4)?;
            } else {
                self.store(bus, a, 4, self.regs.r[t])?;
                self.regs.r[t2] = 0;
            }
            return Ok(());
        }
        let size = match lo >> 4 & 15 {
            k @ (0 | 1) if load => {
                let base = self.get(at, n);
                let m = self.regs.r[(lo & 15) as usize];
                let v = if k == 0 { self.load(bus, base.wrapping_add(m), 1)? } else { self.load(bus, base.wrapping_add(m << 1), 2)? };
                self.regs.r[PC] = at.wrapping_add(4).wrapping_add(v * 2);
                return Ok(());
            }
            4 => 1,
            5 => 2,
            _ => return Err(Fault::Instruction(hi << 16 | lo)),
        };
        if load {
            self.regs.r[t] = self.load(bus, base, size)?;
        } else {
            self.store(bus, base, size, self.regs.r[t])?;
            self.regs.r[(lo & 15) as usize] = 0;
        }
        Ok(())
    }

    fn branches(&mut self, at: u32, hi: u32, lo: u32) -> F<()> {
        let from = at.wrapping_add(4);
        let sign = hi >> 10 & 1;
        let (j1, j2) = (lo >> 13 & 1, lo >> 11 & 1);
        if lo >> 12 & 1 != 0 {
            // always, perhaps with a return address
            let far = sext(sign << 24 | (j1 ^ sign ^ 1) << 23 | (j2 ^ sign ^ 1) << 22 | (hi & 0x3FF) << 12 | (lo & 0x7FF) << 1, 25);
            if lo >> 14 & 1 != 0 {
                self.regs.r[LR] = from | 1;
            }
            self.regs.r[PC] = from.wrapping_add(far);
            return Ok(());
        }
        if lo >> 14 & 1 != 0 {
            return Err(Fault::Instruction(hi << 16 | lo));
        }
        let cond = hi >> 6 & 15;
        if cond < 14 {
            if self.condition(cond) {
                let near = sext(sign << 20 | j2 << 19 | j1 << 18 | (hi & 0x3F) << 12 | (lo & 0x7FF) << 1, 21);
                self.regs.r[PC] = from.wrapping_add(near);
            }
            return Ok(());
        }
        let g = &mut self.regs;
        match hi >> 4 & 0x7F {
            0x38 | 0x39 => {
                let v = g.r[(hi & 15) as usize];
                match lo & 0xFF {
                    0..=3 => (g.n, g.z, g.c, g.v, g.q) = (v >> 31 != 0, v >> 30 & 1 != 0, v >> 29 & 1 != 0, v >> 28 & 1 != 0, v >> 27 & 1 != 0),
                    8 => g.r[SP] = v & !3,
                    16 => g.primask = v & 1 != 0,
                    17 | 18 => g.basepri = v & 0xFF,
                    _ => {}
                }
            }
            0x3A | 0x3B => {} // hints and barriers
            0x3E | 0x3F => {
                let psr = (g.n as u32) << 31 | (g.z as u32) << 30 | (g.c as u32) << 29 | (g.v as u32) << 28 | (g.q as u32) << 27;
                g.r[(lo >> 8 & 15) as usize] = match lo & 0xFF {
                    0..=3 => psr,
                    8 => g.r[SP],
                    16 => g.primask as u32,
                    17 | 18 => g.basepri,
                    _ => 0,
                }
            }
            _ => return Err(Fault::Instruction(hi << 16 | lo)),
        }
        Ok(())
    }

    fn single(&mut self, bus: &mut impl Bus, at: u32, hi: u32, lo: u32) -> F<()> {
        let bad = Err(Fault::Instruction(hi << 16 | lo));
        let (n, t) = ((hi & 15) as usize, (lo >> 12) as usize);
        let size = match hi >> 5 & 3 {
            0 => 1,
            1 => 2,
            2 => 4,
            _ => return bad,
        };
        let load = hi >> 4 & 1 != 0;
        let signed = hi >> 8 & 1 != 0;
        let mut back = None;
        let a = if n == PC {
            if !load {
                return bad;
            }
            let base = at.wrapping_add(4) & !3;
            if hi >> 7 & 1 != 0 { base.wrapping_add(lo & 0xFFF) } else { base.wrapping_sub(lo & 0xFFF) }
        } else {
            let base = self.regs.r[n];
            if hi >> 7 & 1 != 0 {
                base.wrapping_add(lo & 0xFFF)
            } else if lo >> 11 & 1 != 0 {
                let k = lo & 0xFF;
                let moved = if lo >> 9 & 1 != 0 { base.wrapping_add(k) } else { base.wrapping_sub(k) };
                if lo >> 8 & 1 != 0 {
                    back = Some(moved);
                }
                if lo >> 10 & 1 != 0 { moved } else { base }
            } else if lo >> 6 & 31 == 0 {
                base.wrapping_add(self.regs.r[(lo & 15) as usize] << (lo >> 4 & 3))
            } else {
                return bad;
            }
        };
        if load {
            if t == PC && size != 4 {
                return Ok(()); // a hint to fetch ahead
            }
            let mut v = self.load(bus, a, size)?;
            if signed {
                v = sext(v, size * 8);
            }
            if let Some(b) = back {
                self.set(n, b)?;
            }
            return self.set(t, v);
        }
        if signed {
            return bad;
        }
        self.store(bus, a, size, self.regs.r[t])?;
        if let Some(b) = back {
            self.set(n, b)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct NoBus;
    impl Bus for NoBus {
        fn read(&mut self, _: u32, _: u32) -> Option<u32> {
            None
        }
        fn write(&mut self, _: u32, _: u32, _: u32) -> Option<()> {
            None
        }
    }

    fn run(code: &[u16], set: &[(usize, u32)]) -> Cpu {
        let mut cpu = Cpu::new();
        for (i, h) in code.iter().enumerate() {
            cpu.ram[2 * i..2 * i + 2].copy_from_slice(&h.to_le_bytes());
        }
        for &(r, v) in set {
            cpu.regs.r[r] = v;
        }
        cpu.regs.r[PC] = RAM;
        while (cpu.regs.r[PC] - RAM) < 2 * code.len() as u32 {
            cpu.step(&mut NoBus).unwrap();
        }
        cpu
    }

    #[test]
    fn add_and_subtract_set_the_flags() {
        let g = run(&[0x1888], &[(1, 0x7FFF_FFFF), (2, 1)]).regs; // adds r0, r1, r2
        assert_eq!((g.r[0], g.n, g.z, g.c, g.v), (0x8000_0000, true, false, false, true));
        let g = run(&[0x1A88], &[(1, 5), (2, 5)]).regs; // subs r0, r1, r2
        assert_eq!((g.r[0], g.n, g.z, g.c, g.v), (0, false, true, true, false));
    }

    #[test]
    fn an_it_block_runs_only_its_side() {
        // cmp r0, #1; ite eq; moveq r1, #10; movne r1, #20
        let code = [0x2801, 0xBF0C, 0x210A, 0x2114];
        assert_eq!(run(&code, &[(0, 1)]).regs.r[1], 10);
        let g = run(&code, &[(0, 2)]).regs;
        assert_eq!((g.r[1], g.it), (20, 0));
    }

    #[test]
    fn wide_instructions() {
        assert_eq!(run(&[0xFBB1, 0xF0F2], &[(1, 100), (2, 7)]).regs.r[0], 14); // udiv r0, r1, r2
        assert_eq!(run(&[0xFBB1, 0xF0F2], &[(1, 100), (2, 0)]).regs.r[0], 0);
        assert_eq!(run(&[0xF3C1, 0x1007], &[(1, 0xABCD)]).regs.r[0], 0xBC); // ubfx r0, r1, #4, #8
        let g = run(&[0xFBA2, 0x0103], &[(2, 0xFFFF_FFFF), (3, 0xFFFF_FFFF)]).regs; // umull r0, r1, r2, r3
        assert_eq!((g.r[0], g.r[1]), (1, 0xFFFF_FFFE));
    }

    #[test]
    fn an_empty_address_is_a_fault() {
        let mut cpu = Cpu::new();
        cpu.ram[..2].copy_from_slice(&0x6808u16.to_le_bytes()); // ldr r0, [r1]
        cpu.regs.r[PC] = RAM;
        assert_eq!(cpu.step(&mut NoBus), Err(Fault::Address(0)));
    }
}
