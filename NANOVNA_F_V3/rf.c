/*
 * DipStick for NanoVNA-F V3: signal source, receiver switching and sampling.
 * GPL v3 or later, like DipStick.
 *
 * How the board measures. All of this was read out of the stock firmware (v0.6.0), which
 * was run instruction by instruction on a PC to see what it sends to each chip. See README.md.
 *
 *   The receiver converts twice. A synthesizer runs 44.99 MHz above the test signal; the first
 *   mixer output goes through a 45 MHz crystal filter; a fixed 44.84 MHz from a second Si5351
 *   brings it down to 150 kHz for ADC1 channel 6 (PA6). Sampled at 1.5 MHz: 10 samples a cycle.
 *
 *   Test signal   below 23.5 MHz: Si5351 "A", output 1.  From 23.5 MHz: synthesizer 1.
 *                 50 kHz to 6.3 GHz, the range the stock firmware offers. Above 6 GHz the
 *                 MAX2871 runs past its rated 6 GHz, as it does under the stock firmware.
 *   First mixer   synthesizer 2, at every frequency.
 *   Second mixer  Si5351 "B", output 0, 44.84 MHz.
 *
 *   Two board versions, told apart by a strap on PC12 (as the stock firmware does):
 *     PC12 low,  "Rev.B": two MAX2870/2871.  Chip 1: LE PE2, CLK PE4, DATA PE3.  Chip 2: LE PE6, CLK PE5, DATA PE3.
 *     PC12 high, "Rev.D": two LMX2572.  SCK PB13, SDI PB15.  Chip 1: CSB PE3.  Chip 2: CSB PE2.
 *   Both run from the 24 MHz reference.
 *
 *   Si5351 A I2C      SCL PB8, SDA PB9
 *   Si5351 B I2C      SCL PB0, SDA PB1
 *   Source select     PA7 = 0: Si5351;  PA7 = 1: synthesizer 1
 *   Receiver gain     PC1 (weight 2), PC2 (weight 1): steps 0 (lowest) to 3. The stock firmware stays on 0
 *                     for reflection and lets the step follow the signal for port 2; here it follows
 *                     the signal for reflection too (see measure_pair)
 *   Receiver input    PC3 = 1: reference;  PC3 = 0: test port (reflection);
 *                     PC3 = 0 with PC4, PC5, PA1, PA5 = 1: port 2
 *   PA8               high while measuring;  PA9: pulsed low once at start;  PB12, PC10 high;  PE0 low
 */
#include <math.h>
#include "hw.h"
#include "rf.h"

#define RCC_AHBENR  REG(0x40021014)
#define RCC_APB2ENR REG(0x40021018)
#define ADC1_SR    REG(0x40012400)
#define ADC1_CR1   REG(0x40012404)
#define ADC1_CR2   REG(0x40012408)
#define ADC1_SMPR2 REG(0x40012410)
#define ADC1_SQR1  REG(0x4001242C)
#define ADC1_SQR3  REG(0x40012434)
#define ADC1_DR_ADDR 0x4001244C
#define DMA_CCR1   REG(0x40020008)
#define DMA_CNDTR1 REG(0x4002000C)
#define DMA_CPAR1  REG(0x40020010)
#define DMA_CMAR1  REG(0x40020014)

#define XTAL     24000000u
#define IF1_HZ   44990000u       /* first mixer signal sits this far above the test signal */
#define LF_LIMIT 23500000u       /* below this the Si5351 is the source */
#define SI_PLL   768000000u      /* both Si5351 PLLs: 24 MHz x 32 */

static uint8_t rev_d;            /* 1: LMX2572 board, 0: MAX2871 board */

/* ---------------- two Si5351s, each on its own bit-banged I2C ---------------- */
static uint8_t scl = 8, sda = 9;                  /* the bus in use, pins on port B */
static void i2c_bus(int b) { scl = b ? 0 : 8; sda = b ? 1 : 9; }
#define I2C_T 120                 /* about 2.5 us a half clock: a 200 kHz bus */
static void i2c_start(void) { PIN_HI(GPIOB, sda); PIN_HI(GPIOB, scl); spin(I2C_T); PIN_LO(GPIOB, sda); spin(I2C_T); PIN_LO(GPIOB, scl); spin(I2C_T); }
static void i2c_stop(void)  { PIN_LO(GPIOB, sda); spin(I2C_T); PIN_HI(GPIOB, scl); spin(I2C_T); PIN_HI(GPIOB, sda); spin(I2C_T); }
static int i2c_tx(uint8_t b) {
  for (int i = 0; i < 8; i++, b <<= 1) {
    PIN_SET(GPIOB, sda, b & 0x80);
    spin(I2C_T); PIN_HI(GPIOB, scl); spin(I2C_T); PIN_LO(GPIOB, scl);
  }
  PIN_HI(GPIOB, sda); spin(I2C_T); PIN_HI(GPIOB, scl); spin(I2C_T);
  int ack = !((G_IDR(GPIOB) >> sda) & 1);
  PIN_LO(GPIOB, scl); spin(I2C_T);
  return ack;
}
static int si_wn(uint8_t reg, const uint8_t *d, int n) {
  i2c_start();
  int ok = i2c_tx(0xC0) && i2c_tx(reg);
  for (int i = 0; ok && i < n; i++) ok = i2c_tx(d[i]);
  i2c_stop();
  return ok;
}
static int si_w(uint8_t reg, uint8_t v) { return si_wn(reg, &v, 1); }

static uint32_t gcd(uint32_t a, uint32_t b) { while (b) { uint32_t t = a % b; a = b; b = t; } return a; }
/* the three numbers the chip wants for the ratio a + b/c */
static void si_params(uint8_t *r, uint32_t a, uint32_t b, uint32_t c, uint8_t rdiv) {
  uint32_t p1, p2, p3;
  if (b == 0) { p1 = 128 * a - 512; p2 = 0; p3 = 1; }
  else { uint32_t f = (uint32_t)((uint64_t)128 * b / c); p1 = 128 * a + f - 512; p2 = (uint32_t)((uint64_t)128 * b - (uint64_t)c * f); p3 = c; }
  r[0] = (uint8_t)(p3 >> 8); r[1] = (uint8_t)p3;
  r[2] = (uint8_t)(rdiv | ((p1 >> 16) & 3)); r[3] = (uint8_t)(p1 >> 8); r[4] = (uint8_t)p1;
  r[5] = (uint8_t)(((p3 >> 16) & 0xF) << 4 | ((p2 >> 16) & 0xF)); r[6] = (uint8_t)(p2 >> 8); r[7] = (uint8_t)p2;
}
static void si_ratio(uint8_t reg, uint32_t a, uint32_t b, uint32_t c, uint8_t rdiv) {
  uint8_t r[8]; si_params(r, a, b, c, rdiv);
  si_wn(reg, r, 8);
}
static const uint8_t si_down3[3] = {0x80, 0x80, 0x80};
/* What the stock firmware sends to each of the two chips at start-up */
static int si_init(int bus) {
  i2c_bus(bus);
  int ok = si_w(3, 0xFF);
  si_wn(16, si_down3, 3);
  si_w(183, 0xC0);                 /* crystal load */
  si_ratio(26, 32, 0, 1, 0);       /* both PLLs at 24 MHz x 32 = 768 MHz */
  si_ratio(34, 32, 0, 1, 0);
  si_w(177, 0xA0);
  si_ratio(58, 104, 0, 1, 0);      /* third output, as the stock firmware sets it */
  si_w(18, 0x6C);
  si_w(3, 0x00);
  return ok;
}
/* Si5351 B, output 0: 768 MHz / (17 + 143/1121) = 44.84 MHz exactly, the second mixer signal */
static void si_lo2(void) {
  i2c_bus(1);
  si_ratio(34, 32, 0, 1, 0);
  si_ratio(42, 17, 143, 1121, 0);
  si_w(16, 0x0C);
}
static int8_t si_src_on = -1;     /* Si5351 A as the test signal: -1 not set yet, 0 off, 1 on */
/* Test signal from Si5351 A, output 1. f128 is the frequency in 1/128 Hz (below 23.5 MHz). */
static void si_source(uint32_t f128) {
  i2c_bus(0);
  if (si_src_on != 1) { si_w(3, 0xFE); si_wn(17, si_down3, 3); }
  uint8_t rdiv = 0;
  uint64_t pll = (uint64_t)SI_PLL * 128u;
  if (f128 <= 500000u * 128u) { rdiv = 0x60; pll /= 64; }   /* extra divide by 64 up to 500 kHz, */
  else if (f128 <= 4000000u * 128u) { rdiv = 0x30; pll /= 8; }   /* by 8 up to 4 MHz, as the stock firmware does */
  uint32_t a = (uint32_t)(pll / f128), num = (uint32_t)(pll % f128), den = f128;
  if (num) { uint32_t g = gcd(num, den); num /= g; den /= g; }
  if (den >= (1u << 20)) {                                  /* not exact: the nearest the chip can do */
    num = (uint32_t)(((uint64_t)num * 1048575u + den / 2) / den); den = 1048575u;
    if (num == den) { a++; num = 0; }
  }
  si_ratio(50, a, num, den, rdiv);
  si_w(17, (uint8_t)(num ? 0x2C : 0x6C));                   /* from PLL B; whole-number mode when it is one */
  if (si_src_on != 1) { si_w(177, 0xAC); si_w(3, 0xFC); }
  si_src_on = 1;
}
static void si_source_off(void) {
  if (si_src_on == 0) return;
  i2c_bus(0);
  si_w(3, 0xFE); si_wn(17, si_down3, 3);
  si_src_on = 0;
}

/* ---------------- Rev.D: two LMX2572 ---------------- */
/* who: 1 = chip 1 (test signal), 2 = chip 2 (first mixer), 3 = both at once */
static void lmx_w(int who, uint8_t reg, uint16_t val) {
  enum { T = 12 };
  uint32_t cs = (who & 1 ? 1u << 3 : 0) | (who & 2 ? 1u << 2 : 0);
  G_BSRR(GPIOE) = cs; spin(T);
  G_BSRR(GPIOE) = cs << 16; spin(T);
  uint32_t w = (uint32_t)reg << 16 | val;
  for (int i = 0; i < 24; i++, w <<= 1) {
    PIN_SET(GPIOB, 15, w & 0x800000u); spin(T);
    PIN_HI(GPIOB, 13); spin(T);
    PIN_LO(GPIOB, 13);
  }
  spin(T); G_BSRR(GPIOE) = cs; spin(T);
}
/* Registers 125 down to 1, as the stock firmware loads them */
static const uint16_t lmx_regs[125] = {
  0x2288, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x7802,
  0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0007, 0x4440, 0x0960, 0x0000, 0x0000,
  0x0000, 0x0960, 0x38E4, 0xFFF8, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000,
  0x0000, 0x0000, 0x0000, 0x59E7, 0x4951, 0x0001, 0xB399, 0x96A6, 0x0000, 0x0000, 0x0140, 0x0037,
  0x0000, 0x000C, 0x0A40, 0x0000, 0x003F, 0x0001, 0x0081, 0xC350, 0x0000, 0x03E8, 0x0000, 0x01F4,
  0x0000, 0x1388, 0x0000, 0x00AF, 0x00A8, 0x03E8, 0x0001, 0x9001, 0x0020, 0x0000, 0x0000, 0x0000,
  0x0000, 0x0421, 0x0080, 0x0080, 0x4180, 0x03E0, 0x0300, 0x07F0, 0xC61F, 0x1FA3, 0x2400, 0x00F4,
  0x0000, 0x0000, 0x3600, 0x016E, 0x0305, 0x010A, 0x0004, 0x0010, 0x1E01, 0x05BF, 0xC3E6, 0x18A6,
  0x0000, 0x0488, 0x0002, 0x0808, 0x0624, 0x071A, 0x007C, 0x0001, 0x0409, 0x7048, 0x27B7, 0x0064,
  0x00CC, 0x0080, 0x060E, 0x1820, 0x4000, 0x5001, 0xB018, 0x10F8, 0x0004, 0x2000, 0x00B2, 0x0802,
  0x30C8, 0x0A43, 0x0782, 0x0500, 0x0808,
};
static void lmx_init(void) {
  delay_ms(10);
  lmx_w(3, 0, 0x2012);                               /* reset */
  lmx_w(3, 0, 0x201C);
  for (int i = 0; i < 125; i++) lmx_w(3, (uint8_t)(125 - i), lmx_regs[i]);
  delay_ms(10);
  lmx_w(3, 0, 0x201C);
  lmx_w(3, 44, 0x0FA3);
  lmx_w(3, 0, 0x201C);
}
/* The chip's six oscillators: range in kHz, and the start values the chip is given for its own
   calibration (tuning capacitor and amplitude at each end of the range). */
static const struct { uint32_t lo, hi; uint16_t c0, c1, a0, a1; } lmx_core[6] = {
  {3200000, 3650000, 131, 19, 138, 137}, {3650000, 4200000, 143, 25, 162, 142}, {4200000, 4650000, 135, 34, 126, 114},
  {4650000, 5200000, 136, 25, 195, 172}, {5200000, 5750000, 133, 20, 190, 163}, {5750000, 6400000, 151, 27, 256, 204},
};
static void lmx_set(int who, uint64_t f) {
  /* The oscillator runs above 3.2 GHz, up to 6.4 GHz. Above 3.2 GHz it goes straight out; lower down
     the output divider (2 .. 256) brings it there. */
  static const uint8_t divcode[8] = {0, 1, 3, 5, 7, 9, 12, 14};
  uint64_t vco = f;
  uint32_t direct = f > 3200000000u, code = 0;
  if (!direct) {
    int k = 1;
    while (k < 8 && (f << k) <= 3200000000ull) k++;
    vco = f << k;
    code = divcode[k - 1];
  }
  uint32_t n = (uint32_t)(vco / XTAL), num = (uint32_t)(vco % XTAL);   /* the fraction is in 24 millionths: 1 Hz steps */
  uint32_t khz = (uint32_t)(vco / 1000u);
  int core = 0;
  while (core < 5 && vco > (uint64_t)lmx_core[core].hi * 1000u) core++;   /* exactly on a boundary: the lower one, as the stock firmware */
  uint32_t off = khz > lmx_core[core].lo ? khz - lmx_core[core].lo : 0, span = lmx_core[core].hi - lmx_core[core].lo;
  uint32_t cap = lmx_core[core].c0 - off * (uint32_t)(lmx_core[core].c0 - lmx_core[core].c1) / span;
  uint32_t amp = lmx_core[core].a0 - off * (uint32_t)(lmx_core[core].a0 - lmx_core[core].a1) / span;
  lmx_w(who, 78, (uint16_t)(cap << 1 | 1));
  lmx_w(who, 75, (uint16_t)(0x0800 | code << 6));
  lmx_w(who, 45, (uint16_t)(0xC61F | direct << 11));
  lmx_w(who, 43, (uint16_t)num);
  lmx_w(who, 42, (uint16_t)(num >> 16));
  lmx_w(who, 39, (uint16_t)XTAL);                              /* fraction denominator, low half */
  lmx_w(who, 37, (uint16_t)(0x0005 | (vco <= 4650000000ull ? 2u : 3u) << 8));
  lmx_w(who, 36, (uint16_t)n);
  lmx_w(who, 20, (uint16_t)(0x4048 | (uint32_t)(core + 1) << 11));
  lmx_w(who, 17, (uint16_t)amp);
  lmx_w(who, 44, 0x0FA3);
  lmx_w(who, 44, (uint16_t)(0x00A3 | (f < 3700000000u ? 10u : 15u) << 8));   /* output level */
  lmx_w(who, 0, 0x201C);                                       /* go: calibrate and lock */
}
static void lmx_mute(int who) {
  lmx_w(who, 44, 0x00E3);
  lmx_w(who, 0, 0x201C);
}

/* ---------------- Rev.B: two MAX2870 / MAX2871 ---------------- */
#define MAX_STEP 10000u           /* oscillator step: 24 MHz / 2400 */
static void max_w(int n, uint32_t v) {
  int le = n ? 6 : 2, ck = n ? 5 : 4;
  enum { T = 12 };
  PIN_LO(GPIOE, ck); PIN_LO(GPIOE, le); spin(T);
  for (int i = 0; i < 32; i++, v <<= 1) {
    PIN_SET(GPIOE, 3, v & 0x80000000u); spin(T);
    PIN_HI(GPIOE, ck); spin(T);
    PIN_LO(GPIOE, ck);
  }
  spin(T); PIN_HI(GPIOE, le); spin(T);
}
static void max_init(void) {
  static const uint32_t init[6] = {0x00400005, 0x618E0024, 0x0100800B, 0x10005EC2, 0x20004B01, 0x00008000};
  for (int n = 0; n < 2; n++)
    for (int pass = 0; pass < 2; pass++) {               /* the chip wants its registers loaded twice after power-up */
      for (int i = 0; i < 6; i++) max_w(n, init[i]);
      delay_ms(20);
    }
}
/* Output divider (as the power of two) that puts the oscillator at 3 GHz or above; f128 in 1/128 Hz */
static int max_div(uint64_t f128) {
  int d = 0;
  while (d < 7 && (f128 << d) < (uint64_t)3000000000u * 128u) d++;
  return d;
}
/* oscillator frequency in 10 kHz steps -> register 0 */
static uint32_t max_r0(uint32_t steps) { return (steps / 2400u) << 15 | (steps % 2400u) << 3; }
/* Register 2 for a chip putting out f128 (1/128 Hz): the stock firmware lowers the charge pump current
   while a chip's output is above 2569.000 and below 2784.000 MHz, counted in whole kHz. (It sends the
   normal value to chip 2 only, so chip 1 keeps the low current after leaving that range until chip 2's
   turn comes; here each chip is always sent its own.) */
static uint32_t max_r2(uint64_t f128) {
  uint32_t khz = (uint32_t)(f128 / 128000u);
  return khz > 2569000u && khz < 2784000u ? 0x10004EC2u : 0x10005EC2u;
}
/* Register 4 carries the output divider and the output level. The stock firmware raises the level
   to the chip's third step where the board loses more signal: from 5300 MHz on chip 1 (which it
   otherwise runs at the lowest step) and from 4300 MHz on chip 2 (otherwise at the second). */
static uint32_t max_r4(int chip2, uint32_t steps, int div) {
  uint64_t hz = ((uint64_t)steps * MAX_STEP) >> div;
  uint32_t level = hz >= (chip2 ? 4300000000ull : 5300000000ull) ? 0x34u : chip2 ? 0x2Cu : 0x24u;
  return 0x618E0000u | level | (uint32_t)div << 20;
}
static void max_lo(uint32_t steps, int div) {
  max_w(1, max_r2(((uint64_t)steps * MAX_STEP * 128u) >> div));
  max_w(1, max_r4(1, steps, div));
  max_w(1, max_r0(steps));
}
static void max_mute(void) {
  max_w(0, 0); max_w(1, 0);
  max_w(0, 4); max_w(1, 4);
}

/* ---------------- switches ---------------- */
enum { SW_REF, SW_DUT, SW_THRU };
static void sw_path(int s) {
  int thru = s == SW_THRU;
  PIN_SET(GPIOC, 3, s == SW_REF);
  PIN_SET(GPIOC, 5, thru);
  PIN_SET(GPIOA, 1, thru);
  PIN_SET(GPIOA, 5, thru);
  PIN_SET(GPIOC, 4, thru);
}
static uint8_t gain;             /* receiver gain step, 0 (lowest) to 3; kept from one point to the next */
static void sw_gain(int g) { PIN_SET(GPIOC, 1, g & 2); PIN_SET(GPIOC, 2, g & 1); }
static void sw_source(int synth) {
  PIN_LO(GPIOE, 0);
  PIN_SET(GPIOA, 7, synth);
  sw_gain(gain);
}

/* ---------------- sampling ---------------- */
#define NBUF   3000u             /* multiple of 10, so a buffer position also tells the phase */
#define SETTLE 450u              /* samples to skip after moving a switch (300 us: the 45 MHz filter is narrow) */
#define SETTLE_GAIN 1500u        /* and after a change of receiver gain (1 ms) */
static uint16_t adc_buf[NBUF];
static uint32_t rd;
static int adc_dead;
static const int16_t tab_cos[10] = {32767, 26509, 10126, -10126, -26509, -32767, -26509, -10126, 10126, 26509};
static const int16_t tab_sin[10] = {0, 19260, 31163, 31163, 19260, 0, -19260, -31163, -31163, -19260};

static uint32_t adc_wr(void) { uint32_t n = DMA_CNDTR1; return (n && n <= NBUF) ? NBUF - n : 0; }
static uint32_t adc_avail(void) {
  uint32_t spins = 0;
  for (;;) {
    uint32_t w = adc_wr(), av = w >= rd ? w - rd : w + NBUF - rd;
    if (av) return av;
    if (++spins > 400000u) { adc_dead = 1; return 0; }
  }
}
static void adc_skip(uint32_t n) {
  while (n && !adc_dead) {
    uint32_t av = adc_avail();
    if (av > n) av = n;
    rd += av; if (rd >= NBUF) rd -= NBUF;
    n -= av;
  }
}
static void adc_acc(uint32_t n, cf_t *z, int *lo, int *hi) {
  int64_t si = 0, sq = 0;
  int mn = 4095, mx = 0;
  uint32_t ph = rd % 10;
  while (n && !adc_dead) {
    uint32_t av = adc_avail();
    if (av > n) av = n;
    n -= av;
    while (av--) {
      int32_t s = adc_buf[rd];
      si += s * tab_cos[ph];
      sq += s * tab_sin[ph];
      if (s < mn) mn = s;
      if (s > mx) mx = s;
      if (++rd == NBUF) rd = 0;
      if (++ph == 10) ph = 0;
    }
  }
  z->re = (float)si; z->im = -(float)sq;
  if (lo) *lo = mn;
  if (hi) *hi = mx;
}

static int adc_start(void) {
  RCC_AHBENR |= 1;                                   /* DMA1 */
  RCC_APB2ENR |= 1u << 9;                            /* ADC1 */
  pin_mode(GPIOA, 6, PM_ANALOG);
  DMA_CCR1 = 0;
  DMA_CPAR1 = ADC1_DR_ADDR;
  DMA_CMAR1 = (uint32_t)adc_buf;
  DMA_CNDTR1 = NBUF;
  DMA_CCR1 = 0x15A1;                                 /* 16-bit, memory increment, circular, on */
  ADC1_CR1 = 0;
  ADC1_CR2 = 1; delay_ms(2);
  ADC1_CR2 |= 1u << 3;
  for (int i = 0; i < 200000 && (ADC1_CR2 & (1u << 3)); i++) {}
  ADC1_CR2 |= 1u << 2;
  for (int i = 0; i < 200000 && (ADC1_CR2 & (1u << 2)); i++) {}
  ADC1_SMPR2 = 0;                                    /* shortest sample time: 14 clocks per sample */
  ADC1_SQR1 = 0; ADC1_SQR3 = 6;
  ADC1_CR2 = 1u | (1u << 1) | (1u << 8) | (7u << 17) | (1u << 20);   /* on, continuous, DMA, software start */
  ADC1_CR2 |= 1u << 22;
  delay_ms(3);
  uint32_t a = adc_wr(); delay_ms(1);
  return adc_wr() != a || DMA_CNDTR1 != NBUF;
}

/* ---------------- public ---------------- */
int rf_init(void) {
  /* switch and control pins, all low to start with */
  static const struct { uint32_t port; uint8_t pin, mode; } out[] = {
    {GPIOA, 1, PM_OUT50}, {GPIOA, 5, PM_OUT50}, {GPIOA, 7, PM_OUT50}, {GPIOA, 8, PM_OUT50},
    {GPIOC, 1, PM_OUT50}, {GPIOC, 2, PM_OUT50}, {GPIOC, 3, PM_OUT50}, {GPIOC, 4, PM_OUT50}, {GPIOC, 5, PM_OUT50},
    {GPIOE, 0, PM_OUT2},
  };
  for (unsigned i = 0; i < sizeof out / sizeof out[0]; i++) { PIN_LO(out[i].port, out[i].pin); pin_mode(out[i].port, out[i].pin, out[i].mode); }
  /* lines the stock firmware drives at start-up; held at the levels it leaves them at */
  PIN_HI(GPIOC, 10); pin_mode(GPIOC, 10, PM_OUT50);
  PIN_HI(GPIOB, 12); pin_mode(GPIOB, 12, PM_OUT2);
  PIN_HI(GPIOA, 9);  pin_mode(GPIOA, 9, PM_OUT2);
  /* which board: PC12 is strapped high on Rev.D, left open (pulled down here) on Rev.B */
  PIN_LO(GPIOC, 12); pin_mode(GPIOC, 12, PM_IN_PUD);
  /* both I2C buses idle high, open drain */
  PIN_HI(GPIOB, 8); PIN_HI(GPIOB, 9); pin_mode(GPIOB, 8, PM_OD50); pin_mode(GPIOB, 9, PM_OD50);
  PIN_HI(GPIOB, 0); PIN_HI(GPIOB, 1); pin_mode(GPIOB, 0, PM_OD50); pin_mode(GPIOB, 1, PM_OD50);
  delay_ms(10);
  PIN_LO(GPIOA, 9); delay_ms(10);
  PIN_HI(GPIOA, 9); delay_ms(10);
  rev_d = (uint8_t)((G_IDR(GPIOC) >> 12) & 1);

  int flags = rev_d ? RF_REV_D : 0;
  if (si_init(0)) flags |= RF_SI5351_FOUND;
  if (si_init(1)) flags |= RF_LO2_FOUND;
  if (rev_d) {
    PIN_HI(GPIOE, 2); PIN_HI(GPIOE, 3); PIN_LO(GPIOB, 13); PIN_LO(GPIOB, 15);
    pin_mode(GPIOE, 2, PM_OUT50); pin_mode(GPIOE, 3, PM_OUT50);
    pin_mode(GPIOB, 13, PM_OUT50); pin_mode(GPIOB, 15, PM_OUT50);
    lmx_init();
  } else {
    PIN_HI(GPIOE, 2); PIN_HI(GPIOE, 6); PIN_LO(GPIOE, 3); PIN_LO(GPIOE, 4); PIN_LO(GPIOE, 5);
    for (int p = 2; p <= 6; p++) pin_mode(GPIOE, p, PM_OUT50);
    max_init();
  }
  if (adc_start()) flags |= RF_ADC_RUNNING;
  si_lo2();
  PIN_LO(GPIOA, 9); delay_ms(10);                    /* the stock firmware pulses PA9 a second time here */
  PIN_HI(GPIOA, 9); delay_ms(10);
  PIN_HI(GPIOA, 8);                                  /* on for as long as we are measuring */
  return flags;
}

void rf_set_freq(uint64_t f) {
  static int8_t mode = -1;                           /* 0 = Si5351 source, 1 = synthesizer source */
  static uint64_t last;
  if (f == last && mode >= 0) return;                /* already there (one-frequency modes) */
  last = f;
  int m = f >= LF_LIMIT;
  if (rev_d) {
    /* LMX2572: 1 Hz steps, so both signals land exactly where they are asked to */
    if (!m) { lmx_mute(1); si_source((uint32_t)f * 128u); }
    else { si_source_off(); lmx_set(1, f); }
    lmx_set(2, f + IF1_HZ);
  } else {
    /* MAX2871: the oscillator moves in 10 kHz steps. Put the first mixer signal on the nearest step,
       then the test signal exactly 44.99 MHz below it, so the receiver sees exactly 150 kHz. (The test
       signal ends up within 5 kHz of the frequency asked for from 3 GHz up, and closer in proportion
       lower down: 78 Hz steps below 1.9 MHz.) */
    int db = max_div((f + IF1_HZ) * 128u);
    uint32_t sb = (uint32_t)((((f + IF1_HZ) << db) + MAX_STEP / 2) / MAX_STEP);
    uint64_t f128 = (((uint64_t)sb * MAX_STEP * 128u) >> db) - (uint64_t)IF1_HZ * 128u;
    if (!m) {
      if (mode != 0) max_mute();
      si_source((uint32_t)f128);
      max_lo(sb, db);
    } else {
      si_source_off();
      int da = max_div(f128);
      uint32_t sa = (uint32_t)((f128 << da) / ((uint64_t)MAX_STEP * 128u));
      max_w(0, max_r2(((uint64_t)sa * MAX_STEP * 128u) >> da));
      max_w(0, max_r4(0, sa, da));
      max_w(0, max_r0(sa));
      max_lo(sb, db);
    }
  }
  sw_source(m);
  /* settling: the synthesizers pick and lock their oscillator again at every step (the stock firmware waits 1 ms) */
  delay_ms(m != mode ? 30 : rev_d ? 2 : 3);
  mode = (int8_t)m;
}

/* Reference then test port, back to back, both at the same receiver gain, so the gain drops out of
   their ratio. The gain follows the signal, with the limits the stock firmware uses for its port 2
   reading: one step down when a sample comes within 50 counts of either end of the converter's range,
   one step up while the readings together span less than 500 counts. At the lowest step this board's
   reference fills about a fifteenth of the range. */
static int measure_pair(cf_t *ref, cf_t *dut, uint32_t n, int *lo, int *hi) {
  int lowered = 0;
  adc_dead = 0;
  for (int tries = 0; ; tries++) {
    int l1, h1, l2, h2;
    sw_path(SW_REF); rd = adc_wr();
    adc_skip(SETTLE); adc_acc(n, ref, &l1, &h1);
    sw_path(SW_DUT);
    adc_skip(SETTLE); adc_acc(n, dut, &l2, &h2);
    if (l2 < l1) l1 = l2;
    if (h2 > h1) h1 = h2;
    if (lo) *lo = l1;
    if (hi) *hi = h1;
    if (adc_dead || tries >= 4) break;
    if ((l1 <= 50 || h1 >= 4050) && gain > 0) { gain--; lowered = 1; }
    else if (!lowered && gain < 3 && h1 - l1 < 500) gain++;
    else break;
    sw_gain(gain); rd = adc_wr(); adc_skip(SETTLE_GAIN);
  }
  return !adc_dead;
}

int rf_gain(void) { return gain; }

void rf_measure(rf_meas_t *m, uint32_t n) {
  m->ok = measure_pair(&m->ref, &m->dut, n, &m->lo, &m->hi);
  sw_path(SW_THRU);                                  /* "aux" on this board: what comes in at port 2, at the same gain */
  adc_skip(SETTLE); adc_acc(n, &m->aux, 0, 0);
  if (adc_dead) m->ok = 0;
}

/* Reflection only, for sweeps */
int rf_measure_s11(cf_t *g, uint32_t n) {
  cf_t ref, dut;
  measure_pair(&ref, &dut, n, 0, 0);
  float d = ref.re * ref.re + ref.im * ref.im;
  if (adc_dead || d <= 0) { g->re = g->im = 0; return 0; }
  g->re = (dut.re * ref.re + dut.im * ref.im) / d;
  g->im = (dut.im * ref.re - dut.re * ref.im) / d;
  return 1;
}

float rf_level_db(const cf_t *z, uint32_t n) {
  float mag = sqrtf(z->re * z->re + z->im * z->im);
  float pk = 2.0f * mag / ((float)n * 32767.0f);     /* peak, in converter counts */
  if (pk < 0.01f) pk = 0.01f;
  return 20.0f * log10f(pk / 2048.0f);
}
