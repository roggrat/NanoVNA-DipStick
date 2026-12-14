/*
 * DipStick for NanoVNA-F V3: signal source, receiver switching and sampling.
 * Written from scratch for this board. GPL v3 or later, like DipStick.
 *
 * EXPERIMENTAL: this file has never run on a real NanoVNA-F V3. Everything here was worked out by
 * reading what the maker's stock firmware (App v0.6.0) sends to the chips, and the tuning code was
 * compared with that firmware in an emulator: 370 frequencies and the start-up sequence, both board
 * types. `make v3check` builds this file for a PC, where it prints what it would send.
 * No SYSJOINT code is included; the register values are the ones their firmware sends.
 *
 * How the board measures:
 *   Two synthesizers make the test signal (synth 1) and the first mixer signal (synth 2), which is
 *   always 44.99 MHz above the test signal. A second Si5351 supplies 44.84 MHz for a second mixer,
 *   so the receiver's output is at 150 kHz, sampled at 1.5 MHz by ADC1 channel 6 (PA6): one cycle
 *   is exactly 10 samples, as on the NanoVNA-F V2.
 *   Below 23.5 MHz the test signal comes from the first Si5351 (CLK1) instead of synth 1.
 *   Two kinds of board exist, told apart by PC12:
 *     PC12 high: LMX2572-type synthesizers, 1 Hz steps
 *     PC12 low:  MAX2870-type synthesizers. Their oscillator moves in 10 kHz steps and an output
 *                divider (1 to 128) brings it down, so the step at the output is 10 kHz from 3 GHz up
 *                and halves with each octave below that: 78 Hz below 1.9 MHz. See rf_set_freq().
 *
 *   Si5351 A (low band signal)   SCL PB8, SDA PB9
 *   Si5351 B (44.84 MHz)         SCL PB0, SDA PB1
 *   LMX type:  clock PB13, data PB15, select PE3 (synth 1), PE2 (synth 2)
 *   MAX type:  data PE3; synth 1 clock PE4, latch PE2; synth 2 clock PE5, latch PE6
 *   Synth reset / enable         PA9 (pulsed at start-up), PB12 held high
 *   Source select                PA7 = 1: synthesizers (23.5 MHz and up); 0: Si5351
 *   Receiver gain                PC1, PC2 (four steps)
 *   Receiver input               PC3 = 1, PC4 PC5 PA1 PA5 = 0: first reading; all five 0: second reading
 *   PA8                          high while measuring (the stock firmware does the same)
 *
 * Not known yet: which of the two readings is the reference and which the test port (taken here as
 * first = reference; a calibration corrects it either way), and the port 2 (S21) switch setting.
 */
#include <math.h>
#include "rf.h"

#define XTAL      24000000u
#define IF1_HZ    44990000u      /* synth 2 runs this far above the test signal */
#define LO2_HZ    44840000u      /* second mixer: leaves 150 kHz */
#define LOW_LIMIT 23500000u      /* below this the Si5351 is the source */
#define PLL_HZ    (XTAL * 32u)   /* both Si5351 PLLs: 768 MHz */

#ifdef V3_TEST
/* ---------------- on a PC: print what would be sent, for comparison with the stock firmware ---------------- */
#include <stdio.h>
#include <stdlib.h>
static void delay_ms(uint32_t ms) { printf("delay %u\n", (unsigned)ms); }
static int si_wn(int bus, uint8_t reg, const uint8_t *d, int n) {
  printf("I2C-%c: S c0 %02x", bus ? 'B' : 'A', reg);
  for (int i = 0; i < n; i++) printf(" %02x", d[i]);
  printf(" P\n");
  return 1;
}
static void lmx_write(int dev, uint32_t v) { printf("lmx %d %06x\n", dev, (unsigned)v); }
static void max_write(int n, uint32_t v) { printf("max%d: %08x (32 bits)\n", n + 1, (unsigned)v); }
#else
#include "hw.h"
/* ---------------- Si5351 over bit-banged I2C, two buses on port B ---------------- */
#define I2C_T 120                 /* about 2.5 us a half clock: a 200 kHz bus */
static uint8_t scl = 8, sda = 9;
static void i2c_bus(int b) { scl = b ? 0 : 8; sda = b ? 1 : 9; }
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
static int si_wn(int bus, uint8_t reg, const uint8_t *d, int n) {
  i2c_bus(bus);
  i2c_start();
  int ok = i2c_tx(0xC0) && i2c_tx(reg);
  for (int i = 0; ok && i < n; i++) ok = i2c_tx(d[i]);
  i2c_stop();
  return ok;
}
/* LMX type: 24 bits, first bit first, data taken on the rising clock. dev 1, 2, or 3 = both */
static void lmx_write(int dev, uint32_t v) {
  enum { T = 20 };                                  /* about 0.5 us a half clock */
  PIN_LO(GPIOB, 13);
  if (dev & 1) PIN_LO(GPIOE, 3);
  if (dev & 2) PIN_LO(GPIOE, 2);
  spin(T);
  for (int i = 0; i < 24; i++, v <<= 1) {
    PIN_SET(GPIOB, 15, v & 0x800000u); spin(T); PIN_HI(GPIOB, 13); spin(T); PIN_LO(GPIOB, 13);
  }
  spin(T);
  PIN_HI(GPIOE, 3); PIN_HI(GPIOE, 2); spin(T);
}
/* MAX type: 32 bits, the low 3 bits are the register number. n = 0: synth 1, 1: synth 2 */
static void max_write(int n, uint32_t v) {
  int le = n ? 6 : 2, sck = n ? 5 : 4, sdi = 3;
  enum { T = 20 };
  PIN_LO(GPIOE, le); PIN_LO(GPIOE, sck); spin(T);
  for (int i = 0; i < 32; i++, v <<= 1) {
    PIN_SET(GPIOE, sdi, v & 0x80000000u); spin(T); PIN_HI(GPIOE, sck); spin(T); PIN_LO(GPIOE, sck);
  }
  spin(T); PIN_HI(GPIOE, le); spin(T); PIN_LO(GPIOE, le);
}
#endif

static int si_w(int bus, uint8_t reg, uint8_t v) { return si_wn(bus, reg, &v, 1); }
static int8_t is_lmx = 1;        /* which kind of synthesizer this board has */

/* ---------------- Si5351 arithmetic ---------------- */
static uint32_t gcd(uint32_t a, uint32_t b) { while (b) { uint32_t t = a % b; a = b; b = t; } return a; }
/* the eight bytes the chip wants for the ratio a + b/c; returns 1 if the ratio is a whole number */
static int si_params(uint8_t *r, uint32_t a, uint32_t b, uint32_t c, uint8_t rdiv) {
  uint32_t p1, p2, p3;
  if (b) { uint32_t g = gcd(b, c); b /= g; c /= g; }
  while (c >= (1u << 20)) { b >>= 1; c >>= 1; }
  if (b == 0) { p1 = 128 * a - 512; p2 = 0; p3 = 1; }
  else { uint32_t f = 128 * b / c; p1 = 128 * a + f - 512; p2 = 128 * b - c * f; p3 = c; }
  r[0] = (uint8_t)(p3 >> 8); r[1] = (uint8_t)p3;
  r[2] = (uint8_t)(rdiv | ((p1 >> 16) & 3)); r[3] = (uint8_t)(p1 >> 8); r[4] = (uint8_t)p1;
  r[5] = (uint8_t)(((p3 >> 16) & 0xF) << 4 | ((p2 >> 16) & 0xF)); r[6] = (uint8_t)(p2 >> 8); r[7] = (uint8_t)p2;
  return b == 0;
}
static int si_init(int bus) {
  static const uint8_t pd[3] = {0x80, 0x80, 0x80};
  uint8_t r[8];
  int ok = si_w(bus, 3, 0xFF);
  si_wn(bus, 16, pd, 3);
  si_w(bus, 183, 0xC0);                             /* crystal load */
  si_params(r, 32, 0, 1, 0);                        /* both PLLs at 24 MHz x 32 = 768 MHz */
  si_wn(bus, 26, r, 8);
  si_wn(bus, 34, r, 8);
  si_w(bus, 177, 0xA0);
  si_params(r, 104, 0, 1, 0);                       /* third output as the stock firmware sets it */
  si_wn(bus, 58, r, 8);
  si_w(bus, 18, 0x6C);
  si_w(bus, 3, 0x00);
  return ok;
}
/* second mixer signal: Si5351 B, output 0 */
static void si_lo2(void) {
  uint8_t r[8];
  si_params(r, 32, 0, 1, 0);
  si_wn(1, 34, r, 8);
  uint32_t a = PLL_HZ / LO2_HZ;
  si_params(r, a, PLL_HZ - a * LO2_HZ, LO2_HZ, 0);
  si_wn(1, 42, r, 8);
  si_w(1, 16, 0x0C);
}
/* test signal below 23.5 MHz: Si5351 A, output 1. f128 is the frequency in 1/128 Hz: on MAX-type
   boards the test signal follows the first mixer signal's steps, which are not whole hertz */
static void si_low(uint32_t f128) {
  uint8_t r[8], rdiv = 0;
  uint64_t pll = (uint64_t)PLL_HZ * 128u;
  if (f128 <= 500000u * 128u) { rdiv = 0x60; pll /= 64; }         /* extra divide by 64 */
  else if (f128 <= 4000000u * 128u) { rdiv = 0x30; pll /= 8; }    /* extra divide by 8 */
  uint32_t a = (uint32_t)(pll / f128);
  int whole = si_params(r, a, (uint32_t)(pll % f128), f128, rdiv);   /* a whole number of hertz gives what it gave before */
  si_wn(0, 50, r, 8);
  si_w(0, 17, whole ? 0x6C : 0x2C);
  si_w(0, 177, 0xAC);                               /* restart the PLLs */
  si_w(0, 3, 0xFC);                                 /* outputs 0 and 1 on */
  delay_ms(3);
}

/* ---------------- LMX2572-type synthesizers ---------------- */
/* Start-up register values, R125 down to R1, as the stock firmware sends them */
static const uint16_t lmx_init_tab[125] = {
  0x2288, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x7802, 0x0000, 0x0000, 0x0000, 0x0000,
  0x0000, 0x0000, 0x0000, 0x0007, 0x4440, 0x0960, 0x0000, 0x0000, 0x0000, 0x0960, 0x38E4, 0xFFF8, 0x0000, 0x0000, 0x0000, 0x0000,
  0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x59E7, 0x4951, 0x0001, 0xB399, 0x96A6, 0x0000, 0x0000, 0x0140, 0x0037,
  0x0000, 0x000C, 0x0A40, 0x0000, 0x003F, 0x0001, 0x0081, 0xC350, 0x0000, 0x03E8, 0x0000, 0x01F4, 0x0000, 0x1388, 0x0000, 0x00AF,
  0x00A8, 0x03E8, 0x0001, 0x9001, 0x0020, 0x0000, 0x0000, 0x0000, 0x0000, 0x0421, 0x0080, 0x0080, 0x4180, 0x03E0, 0x0300, 0x07F0,
  0xC61F, 0x1FA3, 0x2400, 0x00F4, 0x0000, 0x0000, 0x3600, 0x016E, 0x0305, 0x010A, 0x0004, 0x0010, 0x1E01, 0x05BF, 0xC3E6, 0x18A6,
  0x0000, 0x0488, 0x0002, 0x0808, 0x0624, 0x071A, 0x007C, 0x0001, 0x0409, 0x7048, 0x27B7, 0x0064, 0x00CC, 0x0080, 0x060E, 0x1820,
  0x4000, 0x5001, 0xB018, 0x10F8, 0x0004, 0x2000, 0x00B2, 0x0802, 0x30C8, 0x0A43, 0x0782, 0x0500, 0x0808,
};
static void lmx_init(void) {
  lmx_write(3, 0x002012);                           /* reset */
  lmx_write(3, 0x00201C);
  for (int i = 0; i < 125; i++) lmx_write(3, (uint32_t)(125 - i) << 16 | lmx_init_tab[i]);
  lmx_write(3, 0x00201C);
}
static void lmx_off(void) {                         /* both outputs off */
  lmx_write(3, 0x2C00E3);
  lmx_write(3, 0x00201C);
}
/* The six oscillator ranges of the chip (MHz), with the starting values the stock firmware gives
   the chip's own calibration at the bottom and top of each range */
static const struct { uint16_t lo, hi; uint8_t c0, c1; uint16_t a0, a1; } lmx_core[6] = {
  {3200, 3650, 131, 19, 138, 137}, {3650, 4200, 143, 25, 162, 142}, {4200, 4650, 135, 34, 126, 114},
  {4650, 5200, 136, 25, 195, 172}, {5200, 5750, 133, 20, 190, 163}, {5750, 6400, 151, 27, 256, 204},
};
static void lmx_tune(int dev, uint64_t f) {
  static const uint8_t code[8] = {0, 1, 3, 5, 7, 9, 12, 14};   /* output divider 2, 4, ... 256 */
  int direct = f > 3200000000ull;                   /* above 3.2 GHz the oscillator goes straight out, as in the stock firmware */
  int k = 7;                                        /* the largest divider that keeps the oscillator at or under 6.4 GHz */
  while (k > 0 && (f << (k + 1)) > 6400000000ull) k--;
  uint64_t vco = direct ? f : f << (k + 1);
  if (vco > 6400000000ull) vco = 6400000000ull;     /* the chip's limit: 6.3 GHz plus 44.99 MHz stays under it */
  int c = 0;
  while (c < 5 && vco > (uint64_t)lmx_core[c].hi * 1000000u) c++;
  uint64_t lo = (uint64_t)lmx_core[c].lo * 1000000u, span = (uint64_t)(lmx_core[c].hi - lmx_core[c].lo) * 1000000u;
  uint64_t pos = vco > lo ? vco - lo : 0;
  uint32_t cap = lmx_core[c].c0 - (uint32_t)((lmx_core[c].c0 - lmx_core[c].c1) * pos / span);
  uint32_t amp = lmx_core[c].a0 - (uint32_t)((lmx_core[c].a0 - lmx_core[c].a1) * pos / span);
  uint32_t n = (uint32_t)(vco / XTAL), num = (uint32_t)(vco % XTAL);
  lmx_write(dev, 0x4E0000 | (cap << 1) | 1);
  lmx_write(dev, 0x4B0800 | (direct ? 0u : (uint32_t)code[k] << 6));
  lmx_write(dev, direct ? 0x2DCE1F : 0x2DC61F);     /* which of the two takes the output: divider or oscillator */
  lmx_write(dev, 0x2B0000 | (num & 0xFFFF));
  lmx_write(dev, 0x2A0000 | (num >> 16));
  lmx_write(dev, 0x273600);
  lmx_write(dev, c < 3 ? 0x250205 : 0x250305);
  lmx_write(dev, 0x240000 | n);
  lmx_write(dev, 0x144048 | (uint32_t)(c + 1) << 11);
  lmx_write(dev, 0x110000 | amp);
  lmx_write(dev, 0x2C0FA3);
  lmx_write(dev, f < 3700000000ull ? 0x2C0AA3 : 0x2C0FA3);   /* output on, at the level stock uses below and from 3.7 GHz */
  lmx_write(dev, 0x00201C);                         /* start the chip's calibration */
}

/* ---------------- MAX2870-type synthesizers ---------------- */
static void max_init(void) {
  static const uint32_t init[6] = {0x00400005, 0x618E0024, 0x0100800B, 0x10005EC2, 0x20004B01, 0x00008000};
  for (int n = 0; n < 2; n++)
    for (int k = 0; k < 12; k++) max_write(n, init[k % 6]);   /* R5 down to R0, twice */
}
#define MAX_STEP 10000u           /* the oscillator's step: 24 MHz / 2400 */
/* the output divider, as a power of two, that puts the oscillator at 3 GHz or more; f128 in 1/128 Hz */
static int max_div(uint64_t f128) {
  int d = 0;
  while (d < 7 && (f128 << d) < (uint64_t)3000000000u * 128u) d++;
  return d;
}
/* synth n to `steps` oscillator steps of 10 kHz, divided by 2^d at the output */
static void max_tune(int n, uint32_t steps, int d) {
  uint32_t khz = (uint32_t)((((uint64_t)steps * MAX_STEP) >> d) / 1000u);     /* what comes out, in whole kHz */
  /* Register 2: the stock firmware halves the charge pump current from 2569.001 to 2783.999 MHz.
     (Outside that range it sends the normal value to synth 2 only; here each synth gets its own.) */
  max_write(n, khz >= 2569001u && khz < 2784000u ? 0x10004EC2 : 0x10005EC2);
  /* Register 4: divider and output level (synth 1 steps up at 5.3 GHz, synth 2 at 4.3 GHz) */
  max_write(n, 0x618E0004u | ((uint32_t)d << 20) | (n ? (khz < 4300000u ? 0x28 : 0x30) : (khz < 5300000u ? 0x20 : 0x30)));
  max_write(n, (steps / 2400u) << 15 | (steps % 2400u) << 3);
}

/* ---------------- tuning ---------------- */
static void v3_tune(uint64_t f) {
  static const uint8_t pd[3] = {0x80, 0x80, 0x80};
  /* MAX type: neither synth can make every frequency, and the receiver only hears the test signal
     when the two are exactly 44.99 MHz apart. So put the first mixer signal (synth 2) on its nearest
     step, and the test signal exactly 44.99 MHz below that. Below 23.5 MHz the Si5351 makes it;
     above, synth 1 can, because it is the lower of the two: its divider is the same or larger, so
     its steps are the same or finer, and 44.99 MHz is a whole number of them. The test signal is
     then never further from the frequency asked for than half a step of synth 2. (Rounding the
     frequency asked for to 10 kHz, as this file did before, put a 137 kHz request on 140 kHz.) */
  int d2 = 0;
  uint32_t s2 = 0;
  uint64_t f128 = f * 128u;                          /* the test signal, in 1/128 Hz */
  if (!is_lmx) {
    d2 = max_div((f + IF1_HZ) * 128u);
    s2 = (uint32_t)((((f + IF1_HZ) << d2) + MAX_STEP / 2) / MAX_STEP);
    f128 = (((uint64_t)s2 * MAX_STEP * 128u) >> d2) - (uint64_t)IF1_HZ * 128u;
  }
  static uint8_t max1_off;                           /* MAX type: synth 1 has been switched off for the low band */
  if (f < LOW_LIMIT) {
    if (is_lmx) lmx_off();
    else if (!max1_off) {                            /* synth 1 is not the source here: off, with the two words the stock firmware sends */
      max_write(0, 0x00000000);
      max_write(0, 0x00000004);
      max1_off = 1;
    }
    si_w(0, 3, 0xFE);
    si_wn(0, 17, pd, 3);
    si_low((uint32_t)f128);
    if (is_lmx) lmx_tune(2, f + IF1_HZ);
    else max_tune(1, s2, d2);
  } else {
    max1_off = 0;                                    /* max_tune() below sends registers 2, 4 and 0, which turns it on again */
    si_w(0, 3, 0xFE);
    si_wn(0, 17, pd, 3);
    if (is_lmx) { lmx_tune(1, f); lmx_tune(2, f + IF1_HZ); }
    else {
      int d1 = max_div(f128);
      max_tune(0, (uint32_t)((f128 << d1) / ((uint64_t)MAX_STEP * 128u)), d1);
      max_tune(1, s2, d2);
    }
  }
}

#ifdef V3_TEST
int main(int argc, char **argv) {                   /* v3check <lmx 0|1> <Hz> | init */
  if (argc < 3) return 1;
  is_lmx = (int8_t)atoi(argv[1]);
  if (argv[2][0] == 'i') {
    si_init(0); si_init(1);
    if (is_lmx) lmx_init(); else max_init();
    si_lo2();
  } else v3_tune(strtoull(argv[2], 0, 10));
  return 0;
}
#else

/* ---------------- switches ---------------- */
enum { SW_REF, SW_DUT };
static void sw_bridge(int s) {
  PIN_SET(GPIOC, 3, s == SW_REF);
  PIN_LO(GPIOC, 4); PIN_LO(GPIOC, 5); PIN_LO(GPIOA, 1); PIN_LO(GPIOA, 5);
}
static uint8_t gain;             /* 0 (lowest) .. 3; kept from one point to the next */
static void sw_gain(int g) { PIN_SET(GPIOC, 1, g & 2); PIN_SET(GPIOC, 2, g & 1); }

/* ---------------- sampling (the same scheme as the NanoVNA-F V2) ---------------- */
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
#define RCC_AHBENR_ REG(0x40021014)
#define RCC_APB2ENR_ REG(0x40021018)
#define CYCLE  10u               /* samples in one 150 kHz cycle */
#define NBUF   3000u             /* multiple of CYCLE, so a buffer position also tells the phase */
#define SETTLE 300u              /* samples to skip after moving a switch (200 us) */
#define SETTLE_GAIN 1500u        /* and after a gain change (1 ms) */
static uint16_t adc_buf[NBUF];
static uint32_t rd;
static int adc_dead;
static const int16_t tab_cos[CYCLE] = {32767, 26509, 10126, -10126, -26509, -32767, -26509, -10126, 10126, 26509};
static const int16_t tab_sin[CYCLE] = {0, 19260, 31163, 31163, 19260, 0, -19260, -31163, -31163, -19260};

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
  uint32_t ph = rd % CYCLE;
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
      if (++ph == CYCLE) ph = 0;
    }
  }
  z->re = (float)si; z->im = -(float)sq;
  if (lo) *lo = mn;
  if (hi) *hi = mx;
}
static int adc_start(void) {
  RCC_AHBENR_ |= 1;                                  /* DMA1 */
  RCC_APB2ENR_ |= 1u << 9;                           /* ADC1 */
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
  static const struct { uint32_t port; uint8_t pin; } out[] = {
    {GPIOA, 1}, {GPIOA, 5}, {GPIOA, 7}, {GPIOA, 8}, {GPIOA, 9},
    {GPIOC, 1}, {GPIOC, 2}, {GPIOC, 3}, {GPIOC, 4}, {GPIOC, 5},
    {GPIOE, 0}, {GPIOE, 2}, {GPIOE, 3}, {GPIOE, 4}, {GPIOE, 5}, {GPIOE, 6},
    {GPIOB, 12}, {GPIOB, 13}, {GPIOB, 15},
  };
  for (unsigned i = 0; i < sizeof out / sizeof out[0]; i++) { PIN_LO(out[i].port, out[i].pin); pin_mode(out[i].port, out[i].pin, PM_OUT50); }
  PIN_LO(GPIOC, 12); pin_mode(GPIOC, 12, PM_IN_PUD);         /* board type: pulled down, read below */
  /* both I2C buses idle high, open drain */
  PIN_HI(GPIOB, 8); PIN_HI(GPIOB, 9); PIN_HI(GPIOB, 0); PIN_HI(GPIOB, 1);
  pin_mode(GPIOB, 8, PM_OD50); pin_mode(GPIOB, 9, PM_OD50); pin_mode(GPIOB, 0, PM_OD50); pin_mode(GPIOB, 1, PM_OD50);
  PIN_HI(GPIOB, 12);
  PIN_HI(GPIOA, 9); delay_ms(10);                   /* the pulse the stock firmware gives the synthesizers */
  PIN_LO(GPIOA, 9); delay_ms(10);
  PIN_HI(GPIOA, 9); delay_ms(10);
  is_lmx = (int8_t)((G_IDR(GPIOC) >> 12) & 1);
  if (is_lmx) { PIN_HI(GPIOE, 3); PIN_HI(GPIOE, 2); }       /* chip selects idle high */
  int flags = 0;
  if (si_init(0)) flags |= RF_SI5351_FOUND;
  if (si_init(1)) flags |= RF_LO2_FOUND;
  if (is_lmx) lmx_init(); else max_init();
  si_lo2();
  delay_ms(100);
  if (adc_start()) flags |= RF_ADC_RUNNING;
  PIN_HI(GPIOA, 8);                                  /* on for as long as we are measuring */
  sw_gain(gain);
  return flags;
}

int rf_v3_lmx(void) { return is_lmx; }
int rf_v3_gain(void) { return gain; }

void rf_set_freq(uint64_t f) {
  static int8_t mode = -1;                           /* 0 = Si5351, 1 = synthesizer */
  static uint64_t last;
  if (f == last && mode >= 0) return;                /* already there (one-frequency modes) */
  last = f;
  int m = f >= LOW_LIMIT;
  v3_tune(f);
  PIN_LO(GPIOE, 0);
  PIN_SET(GPIOA, 7, m);
  /* settling: the synthesizers re-tune their oscillator each time. (The stock firmware waits 1 ms.
     MAX type: 3 ms is what the port that ran on a Rev.B unit before this one used, on every band.) */
  delay_ms(m != mode ? 30 : is_lmx ? 6 : 3);
  mode = (int8_t)m;
}

/* Reference then test port, back to back, both at the same receiver gain. The gain follows the
   signal: down when a reading comes near the converter's limits, up when both readings are small. */
static int measure_pair(cf_t *ref, cf_t *dut, uint32_t n, int *lo, int *hi) {
  int lowered = 0;
  adc_dead = 0;
  for (int tries = 0; ; tries++) {
    int l1, h1, l2, h2;
    sw_bridge(SW_REF); rd = adc_wr();
    adc_skip(SETTLE); adc_acc(n, ref, &l1, &h1);
    sw_bridge(SW_DUT);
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

void rf_measure(rf_meas_t *m, uint32_t n) {
  m->ok = measure_pair(&m->ref, &m->dut, n, &m->lo, &m->hi);
  m->aux = m->ref;                                   /* no internal standard known on this board */
}

/* Port 2, for the board check: the switch pins as the stock firmware sets them for its port 2
   reading (PC3 low, PC4, PC5, PA1 and PA5 high). DipStick measures on port 1 only; the next
   reading through measure_pair() puts the switches back. */
void rf_v3_port2(cf_t *z, uint32_t n) {
  PIN_LO(GPIOC, 3);
  PIN_HI(GPIOC, 5); PIN_HI(GPIOA, 1); PIN_HI(GPIOA, 5); PIN_HI(GPIOC, 4);
  rd = adc_wr();
  adc_skip(SETTLE); adc_acc(n, z, 0, 0);
  sw_bridge(SW_REF);
}

int rf_measure_s11(cf_t *g, uint32_t n) {
  cf_t ref, dut;
  int ok = measure_pair(&ref, &dut, n, 0, 0);
  float d = ref.re * ref.re + ref.im * ref.im;
  if (!ok || d <= 0) { g->re = g->im = 0; return 0; }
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
#endif
