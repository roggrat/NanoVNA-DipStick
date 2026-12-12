/*
 * DipStick for NanoVNA-F V2: board support (screen, clock, buttons, battery).
 * Written from scratch for this board. GPL v3 or later, like DipStick.
 *
 * Board facts (found by measurement and testing on a Rev.D unit):
 *   MCU      Artery AT32F403A, 12 MHz crystal, 168 MHz
 *   Screen   OTM8009A 480x800 on the parallel bus (FSMC NE1, RS = A16)
 *   Keys     left PC9, middle PC8, right PC7 (pressed = high)
 *   Touch    XPT2046 type, SCK PB3, MISO PB4, MOSI PB5, CS PD6
 *   Battery  PC0 (ADC channel 10), half the battery voltage
 *   Flash    1 MB in two banks; the second bank (0x08080000) is free for us
 */
#include <string.h>
#include "hw.h"
#ifdef DT_FV3
#include "panels.h"                   /* NANOVNA_F_V3: one register table per panel the F V3 has shipped with */
#else
#include "otm8009a_init.h"
#endif

#define RCC_CR      REG(0x40021000)
#define RCC_CFGR    REG(0x40021004)
#define RCC_CIR     REG(0x40021008)
#define RCC_AHBENR  REG(0x40021014)
#define RCC_APB2ENR REG(0x40021018)
#define RCC_MISC2   REG(0x40021054)   /* Artery: bits 5:4 = smooth clock switching */
#define FLASH_ACR   REG(0x40022000)
#define AFIO_MAPR   REG(0x40010004)
#define IWDG_KR     REG(0x40003000)
#define SYST_CSR    REG(0xE000E010)
#define SYST_RVR    REG(0xE000E014)
#define SYST_CVR    REG(0xE000E018)
#define FSMC_BCR1   REG(0xA0000000)
#define FSMC_BTR1   REG(0xA0000004)
#define FSMC_BWTR1  REG(0xA0000104)
#define LCD_CMD (*(volatile uint16_t *)0x60000000)
#define LCD_DAT (*(volatile uint16_t *)0x60020000)

uint32_t cpu_hz = 8000000;

void delay_ms(uint32_t ms) {
  while (ms--) {                      /* SysTick wraps once per millisecond; poll its flag */
    SYST_CVR = 0;
    while (!(SYST_CSR & (1u << 16))) {}
    IWDG_KR = 0xAAAA;                 /* feed the watchdog in case the bootloader started it */
  }
}

void udelay(uint32_t us) {
  uint32_t ticks = us * (cpu_hz / 1000000u), rvr = SYST_RVR + 1, last = SYST_CVR, el = 0;
  while (el < ticks) {
    uint32_t now = SYST_CVR;
    el += last >= now ? last - now : last + rvr - now;
    last = now;
  }
}

void pin_mode(uint32_t port, int pin, uint32_t mode) {
  volatile uint32_t *cr = pin < 8 ? &G_CRL(port) : &G_CRH(port);
  int sh = (pin & 7) * 4;
  *cr = (*cr & ~(0xFu << sh)) | (mode << sh);
}

static int wait_set(volatile uint32_t *r, uint32_t mask, uint32_t want, uint32_t tries) {
  while (tries--) if ((*r & mask) == want) return 1;
  return 0;
}

static void systick(uint32_t hz) {
  cpu_hz = hz;
  SYST_RVR = hz / 1000 - 1;
  SYST_CVR = 0;
  SYST_CSR = 5;                                 /* core clock, counter on, no interrupt */
}

int hw_clock_init(void) {
  /* Back to the internal oscillator, whatever the bootloader left running */
  RCC_CR |= 1;
  wait_set(&RCC_CR, 2, 2, 2000000);
  RCC_CFGR &= ~3u;
  wait_set(&RCC_CFGR, 0xC, 0, 2000000);
  RCC_CR &= ~(1u << 24);                        /* PLL off */
  wait_set(&RCC_CR, 1u << 25, 0, 2000000);
  RCC_CIR = 0x009F0000;
  FLASH_ACR = 0x12;
  RCC_CR |= 1u << 16;                           /* crystal on */
  if (wait_set(&RCC_CR, 1u << 17, 1u << 17, 3000000)) {
    /* 12 MHz x 14 = 168 MHz (bit 31 = PLL range above 72 MHz), APB1 /2, APB2 /2, ADC = APB2 /4 = 21 MHz */
    RCC_CFGR = (1u << 31) | (0xCu << 18) | (1u << 16) | (4u << 8) | (4u << 11) | (1u << 14);
    RCC_CR |= 1u << 24;
    if (wait_set(&RCC_CR, 1u << 25, 1u << 25, 3000000)) {
      RCC_MISC2 |= 0x30;                        /* step the clock up smoothly */
      RCC_CFGR = (RCC_CFGR & ~3u) | 2;
      if (wait_set(&RCC_CFGR, 0xC, 8, 3000000)) {
        for (volatile int i = 0; i < 20000; i++) {}
        RCC_MISC2 &= ~0x30u;
        systick(168000000);
        return 1;
      }
      RCC_CFGR &= ~3u;
      RCC_MISC2 &= ~0x30u;
    }
    RCC_CR &= ~(1u << 24);
    wait_set(&RCC_CR, 1u << 25, 0, 2000000);
  }
  /* Fallback: internal 8 MHz / 2 x 16 = 64 MHz. Screen and keys work, RF timing does not. */
  RCC_CFGR = (0xEu << 18) | (4u << 8) | (2u << 14);
  RCC_CR |= 1u << 24;
  wait_set(&RCC_CR, 1u << 25, 1u << 25, 3000000);
  RCC_CFGR |= 2;
  wait_set(&RCC_CFGR, 0xC, 8, 3000000);
  systick(64000000);
  return 0;
}

void hw_gpio_init(void) {
  RCC_APB2ENR |= 1 | (1 << 2) | (1 << 3) | (1 << 4) | (1 << 5) | (1 << 6);  /* AFIO, GPIOA-E */
  RCC_AHBENR |= 1 << 8;                                                    /* FSMC */
  AFIO_MAPR = (AFIO_MAPR & ~(7u << 24)) | (2u << 24);   /* SWD on, JTAG off: frees PB3, PB4 */
  /* Screen bus: D0-D15, NOE, NWE, NE1, A16 (RS) */
  static const uint8_t pd[] = {0, 1, 4, 5, 7, 8, 9, 10, 11, 14, 15};
  for (unsigned i = 0; i < sizeof pd; i++) pin_mode(GPIOD, pd[i], PM_AF50);
  for (int p = 7; p <= 15; p++) pin_mode(GPIOE, p, PM_AF50);
  FSMC_BCR1 = 0x00001011;
  FSMC_BTR1 = 0x0FF00FF6;
  FSMC_BWTR1 = 0x0FFFFFFF;
#ifdef DT_FV3
  /* F V3: the backlight is on PA2 and PA10 is the buzzer (kept quiet); PD13 resets the screen */
  PIN_HI(GPIOA, 2);  pin_mode(GPIOA, 2, PM_OUT50);
  PIN_LO(GPIOA, 10); pin_mode(GPIOA, 10, PM_OUT2);
  PIN_HI(GPIOD, 13); pin_mode(GPIOD, 13, PM_OUT2);
#else
  /* Backlight PA10 on */
  PIN_HI(GPIOA, 10); pin_mode(GPIOA, 10, PM_OUT50);
#endif
  /* Keys PC7, PC8, PC9: inputs with pull-down */
  G_BSRR(GPIOC) = (1u << (7 + 16)) | (1u << (8 + 16)) | (1u << (9 + 16));
  pin_mode(GPIOC, 7, PM_IN_PUD); pin_mode(GPIOC, 8, PM_IN_PUD); pin_mode(GPIOC, 9, PM_IN_PUD);
  /* Touch chip select PD6 and flash chip select PE1: both idle (high) */
  PIN_HI(GPIOD, 6); pin_mode(GPIOD, 6, PM_OUT2);
  PIN_HI(GPIOE, 1); pin_mode(GPIOE, 1, PM_OUT2);
}

int buttons(void) {
  uint32_t idr = G_IDR(GPIOC);
  return ((idr >> 9) & 1 ? BTN_LEFT : 0) | ((idr >> 8) & 1 ? BTN_MID : 0) | ((idr >> 7) & 1 ? BTN_RIGHT : 0);
}

/* ---- screen ---- */
static void lcd_reg(uint16_t r, uint16_t v) { LCD_CMD = r; LCD_DAT = v; }

static void lcd_table(const uint16_t *t, unsigned n) {
  for (unsigned i = 0; i < n;) {
    uint16_t reg = t[i++], cnt = t[i++];
    if (reg == 0xFFFF) { delay_ms(t[i]); i += cnt; continue; }
    LCD_CMD = reg;
    for (unsigned k = 0; k < cnt; k++) LCD_DAT = t[i++];
    if (reg == 0x1100) delay_ms(120);
  }
}

#ifdef DT_FV3
uint16_t lcd_id[3];
uint8_t lcd_alt;
char lcd_panel;
static uint16_t lcd_rd(uint16_t reg) { LCD_CMD = reg; return LCD_DAT; }
void lcd_init(void) {
  /* The F V3 has shipped with six different panels. Like the stock firmware: reset the panel,
     ask which one it is, and send that panel's own register set. */
  PIN_LO(GPIOD, 13); delay_ms(10);
  PIN_HI(GPIOD, 13); delay_ms(10);
  for (int i = 0; i < 3; i++) lcd_id[i] = lcd_rd((uint16_t)(0x0400 + i));
  uint16_t a = lcd_id[0], b = lcd_id[1], c = lcd_id[2];
#define PANEL(t, ch) do { lcd_panel = ch; lcd_table(t, sizeof t / sizeof t[0]); } while (0)
  if (b == 0x82) PANEL(fv3_panel_a, 'A');
  else if (b == 0x80 && a == 0xA0) PANEL(fv3_panel_b, 'B');
  else if (a == 0x00 && b == 0x80 && c == 0 && lcd_alt) PANEL(fv3_panel_c, 'C');
  else if (a == 0x00 && b == 0x40 && c == 0) PANEL(fv3_panel_d, 'D');
  else if (a == 0xB0 && b == 0x80 && c == 0) PANEL(fv3_panel_e, 'E');
  else PANEL(fv3_panel_f, 'F');
#undef PANEL
#else
void lcd_init(void) {
  /* The bootloader has already reset the panel; send the full register set again and
     switch to DipStick's orientation: native portrait 480 x 800, ports on top. */
  lcd_table(otm_init, sizeof otm_init / sizeof otm_init[0] - 2);   /* last two words are an end marker */
#endif
  lcd_reg(0x3600, 0x00);
  lcd_reg(0x3A00, 0x55);                              /* 16-bit colour */
  delay_ms(10);
}

static void lcd_window(int x, int y, int w, int h) {
  int x1 = x + w - 1, y1 = y + h - 1;
  lcd_reg(0x2A00, x >> 8); lcd_reg(0x2A01, x & 0xFF); lcd_reg(0x2A02, x1 >> 8); lcd_reg(0x2A03, x1 & 0xFF);
  lcd_reg(0x2B00, y >> 8); lcd_reg(0x2B01, y & 0xFF); lcd_reg(0x2B02, y1 >> 8); lcd_reg(0x2B03, y1 & 0xFF);
  LCD_CMD = 0x2C00;
}

void fill(int x, int y, int w, int h, uint16_t c) {
  if (x < 0) { w += x; x = 0; }
  if (y < 0) { h += y; y = 0; }
  if (x + w > LCD_W) w = LCD_W - x;
  if (y + h > LCD_H) h = LCD_H - y;
  if (w <= 0 || h <= 0) return;
  lcd_window(x, y, w, h);
  for (int32_t n = (int32_t)w * h; n > 0; n--) LCD_DAT = c;
}

static uint16_t blend(uint16_t fg, uint16_t bg, int a) {   /* a = 0..15 */
  int r = (((fg >> 11) & 31) * a + ((bg >> 11) & 31) * (15 - a)) / 15;
  int g = (((fg >> 5) & 63) * a + ((bg >> 5) & 63) * (15 - a)) / 15;
  int b = ((fg & 31) * a + (bg & 31) * (15 - a)) / 15;
  return (uint16_t)(r << 11 | g << 5 | b);
}

int text_width(const dt_font_t *f, const char *s) {
  int w = 0;
  for (; *s; s++) { uint8_t c = *s; if (c >= f->first && c <= f->last) w += f->g[c - f->first].adv; }
  return w;
}

static uint8_t tbuf[LCD_W * 48];     /* alpha line buffer, so glyphs can overlap without erasing */
void text(int x, int y, const dt_font_t *f, uint16_t fg, uint16_t bg, int align, const char *s) {
  if (align == 1) x -= text_width(f, s) / 2;
  if (align == 2) x -= text_width(f, s);
  uint16_t ramp[16];
  for (int a = 0; a < 16; a++) ramp[a] = blend(fg, bg, a);
  int top = 1 << 30, bot = -(1 << 30), lft = 1 << 30, rgt = -(1 << 30), cx = x;
  for (const char *c = s; *c; c++) {                 /* bounding box of the inked area */
    uint8_t ch = *c;
    if (ch < f->first || ch > f->last) continue;
    const dt_glyph_t *g = &f->g[ch - f->first];
    if (g->w && g->h) {
      if (cx + g->xo < lft) lft = cx + g->xo;
      if (cx + g->xo + g->w > rgt) rgt = cx + g->xo + g->w;
      if (y + g->yo < top) top = y + g->yo;
      if (y + g->yo + g->h > bot) bot = y + g->yo + g->h;
    }
    cx += g->adv;
  }
  if (lft < 0) lft = 0;
  if (top < 0) top = 0;
  if (rgt > LCD_W) rgt = LCD_W;
  if (bot > LCD_H) bot = LCD_H;
  int bw = rgt - lft, bh = bot - top;
  if (bw <= 0 || bh <= 0 || bw * bh > (int)sizeof tbuf) return;
  memset(tbuf, 0, (size_t)(bw * bh));
  for (; *s; s++) {
    uint8_t ch = *s;
    if (ch < f->first || ch > f->last) continue;
    const dt_glyph_t *g = &f->g[ch - f->first];
    int w = g->w, h = g->h, gx = x + g->xo - lft, gy = y + g->yo - top;
    x += g->adv;
    const uint8_t *d = f->bits + g->off;
    for (int pos = 0, n = w * h; pos < n;) {
      int a, run;
      if (!f->rle) { a = (pos & 1) ? (d[pos >> 1] & 15) : (d[pos >> 1] >> 4); run = 1; }
      else { uint8_t v = *d++; a = v >> 4; run = (v & 15) + 1; }
      for (int k = 0; k < run && pos < n; k++, pos++) {
        int px = gx + pos % w, py = gy + pos / w;
        if (px >= 0 && px < bw && py >= 0 && py < bh) {
          uint8_t *t = &tbuf[py * bw + px];
          if (a > *t) *t = (uint8_t)a;
        }
      }
    }
  }
  lcd_window(lft, top, bw, bh);
  for (int i = 0; i < bw * bh; i++) LCD_DAT = ramp[tbuf[i]];
}

void lcd_blit_swapped(int x, int y, int w, int h, const uint16_t *px) {
  lcd_window(x, y, w, h);
  for (int32_t n = (int32_t)w * h; n > 0; n--, px++) LCD_DAT = (uint16_t)((*px >> 8) | (*px << 8));
}

/* ---- clock: timer 6 counts tenths of a millisecond, we add up the steps ---- */
#define RCC_APB1ENR REG(0x4002101C)
#define TIM6_CR1    REG(0x40001000)
#define TIM6_EGR    REG(0x40001014)
#define TIM6_CNT    REG(0x40001024)
#define TIM6_PSC    REG(0x40001028)
#define TIM6_ARR    REG(0x4000102C)
static uint32_t t_acc;       /* tenths of a millisecond since start */
static uint16_t t_last;
void time_init(void) {
  RCC_APB1ENR |= 1u << 4;
  TIM6_CR1 = 0;
  TIM6_PSC = cpu_hz / 10000u - 1;     /* the timer clock equals the core clock here */
  TIM6_ARR = 0xFFFF;
  TIM6_EGR = 1;
  TIM6_CR1 = 1;
  t_last = (uint16_t)TIM6_CNT;
}
uint32_t now_ms(void) {
  uint16_t c = (uint16_t)TIM6_CNT;
  t_acc += (uint16_t)(c - t_last);
  t_last = c;
  return t_acc / 10u;
}

/* ---- touch panel (XPT2046 type), bit-banged: SCK PB3, MISO PB4, MOSI PB5, CS PD6 ---- */
void touch_init(void) {
  PIN_LO(GPIOB, 3); PIN_LO(GPIOB, 5);
  pin_mode(GPIOB, 3, PM_OUT2); pin_mode(GPIOB, 5, PM_OUT2); pin_mode(GPIOB, 4, PM_IN);
}
static uint16_t tp_read(uint8_t cmd) {
  enum { T = 70 };                                /* about 1.5 us a half clock, as slow as the panel likes */
  PIN_LO(GPIOD, 6);
  spin(T);
  for (int b = 7; b >= 0; b--) {
    PIN_SET(GPIOB, 5, (cmd >> b) & 1);
    spin(T); PIN_HI(GPIOB, 3); spin(T); PIN_LO(GPIOB, 3);
  }
  PIN_LO(GPIOB, 5);
  uint32_t r = 0;
  for (int b = 0; b < 16; b++) {
    spin(T); PIN_HI(GPIOB, 3); spin(T);
    r = (r << 1) | ((G_IDR(GPIOB) >> 4) & 1);
    PIN_LO(GPIOB, 3);
  }
  PIN_HI(GPIOD, 6);
  return (uint16_t)((r >> 3) & 0xFFF);
}
/* Pressure. Either reading alone goes blind along one edge of the panel (Z1 falls to nothing at
   one side, Z2 rises to full scale at another), so the two are combined: about 0 untouched. */
#define TOUCH_Z_MIN 120
static int tp_pressure(void) { int z1 = tp_read(0xB1), z2 = tp_read(0xC1); return z1 + 4095 - z2; }
int touch_raw(int *x, int *y) {
  if (tp_pressure() < TOUCH_Z_MIN) return 0;
  int sx = 0, sy = 0;
  for (int k = 0; k < 4; k++) { sx += tp_read(0xD1); sy += tp_read(0x91); }
  sx /= 4; sy /= 4;
  if (tp_pressure() < TOUCH_Z_MIN) return 0;      /* let go while we were reading */
  if (sx <= 30 || sx >= 4070 || sy <= 30 || sy >= 4070) return 0;
  *x = sx; *y = sy;
  return 1;
}

/* ---- second flash bank ---- */
#define FL_UNLOCK2 REG(0x40022044)
#define FL_STS2    REG(0x4002204C)
#define FL_CTRL2   REG(0x40022050)
#define FL_ADDR2   REG(0x40022054)
static int fl_wait(void) {
  for (uint32_t n = 0; n < 4000000u; n++) {
    uint32_t st = FL_STS2;
    if (!(st & 1)) {                              /* not busy */
      FL_STS2 = 0x34;                             /* clear done and error flags */
      return !(st & 0x14);                        /* no program or protection error */
    }
    if ((n & 0xFFF) == 0) IWDG_KR = 0xAAAA;
  }
  return 0;
}
static void fl_unlock(void) {
  if (FL_CTRL2 & 0x80) { FL_UNLOCK2 = 0x45670123; FL_UNLOCK2 = 0xCDEF89AB; }
}
static int fl_inside(uint32_t addr, uint32_t len) {
  return addr >= FLASH2_BASE && len <= 0x80000u && addr + len <= FLASH2_BASE + 0x80000u;
}
int flash2_erase(uint32_t addr, uint32_t len) {
  if (!fl_inside(addr, len) || (addr & (FLASH2_SECTOR - 1))) return 0;
  int ok = 1;
  fl_unlock();
  /* whole-register writes: nothing left over from the step before can start an erase */
  for (uint32_t a = addr; a < addr + len && ok; a += FLASH2_SECTOR) {
    FL_CTRL2 = 2;                                 /* sector erase */
    FL_ADDR2 = a;
    FL_CTRL2 = 2 | 0x40;                          /* start */
    ok = fl_wait();
    FL_CTRL2 = 0;
  }
  FL_CTRL2 = 0x80;                                /* lock again */
  for (const uint32_t *p = (const uint32_t *)addr; ok && p < (const uint32_t *)(addr + len); p++) ok = *p == 0xFFFFFFFFu;
  return ok;
}
int flash2_write(uint32_t addr, const void *data, uint32_t len) {
  if (!fl_inside(addr, len) || (addr & 1)) return 0;
  const uint8_t *d = (const uint8_t *)data;
  int ok = 1;
  fl_unlock();
  FL_CTRL2 = 1;                                   /* program */
  for (uint32_t i = 0; i < len && ok; i += 2) {
    uint16_t v = (uint16_t)(d[i] | ((i + 1 < len ? d[i + 1] : 0xFF) << 8));
    *(volatile uint16_t *)(addr + i) = v;
    ok = fl_wait();
  }
  FL_CTRL2 = 0;
  FL_CTRL2 = 0x80;
  for (uint32_t i = 0; ok && i < len; i++) ok = ((const uint8_t *)addr)[i] == d[i];
  return ok;
}

/* ---- battery: PC0 on the second converter, one reading at a time ---- */
#define ADC2_SR    REG(0x40012800)
#define ADC2_CR2   REG(0x40012808)
#define ADC2_SMPR1 REG(0x4001280C)
#define ADC2_SQR1  REG(0x4001282C)
#define ADC2_SQR3  REG(0x40012834)
#define ADC2_DR    REG(0x4001284C)
void bat_init(void) {
  RCC_APB2ENR |= 1u << 10;
  pin_mode(GPIOC, 0, PM_ANALOG);
  ADC2_CR2 = 0; delay_ms(1);
  ADC2_SMPR1 = 7u;                                      /* channel 10: longest sample time */
  ADC2_SQR1 = 0; ADC2_SQR3 = 10;
  ADC2_CR2 = (7u << 17) | (1u << 20) | 1u;
  delay_ms(2);
  ADC2_CR2 |= 1u << 3;
  wait_set(&ADC2_CR2, 1u << 3, 0, 200000);
  ADC2_CR2 |= 1u << 2;
  wait_set(&ADC2_CR2, 1u << 2, 0, 200000);
}
int bat_pin_mv(void) {
  int sum = 0;
  for (int k = 0; k < 16; k++) {
    ADC2_SR = 0;
    ADC2_CR2 |= 1u << 22;
    wait_set(&ADC2_SR, 2, 2, 200000);
    sum += ADC2_DR & 0xFFF;
  }
  return sum / 16 * 3300 / 4095;
}

/* ---- small number formatting (no printf) ---- */
char *fmt_int(char *b, int32_t v) {
  char t[12]; int n = 0; uint32_t u = v < 0 ? (uint32_t)-v : (uint32_t)v;
  do { t[n++] = (char)('0' + u % 10); u /= 10; } while (u);
  if (v < 0) *b++ = '-';
  while (n) *b++ = t[--n];
  *b = 0;
  return b;
}
char *fmt_fix(char *b, int32_t v, int dec) {
  int32_t p = 1;
  for (int i = 0; i < dec; i++) p *= 10;
  uint32_t u = v < 0 ? (uint32_t)-v : (uint32_t)v;
  if (v < 0) *b++ = '-';
  b = fmt_int(b, (int32_t)(u / (uint32_t)p));
  if (dec) {
    *b++ = '.';
    uint32_t fr = u % (uint32_t)p;
    for (int32_t q = p / 10; q > 0; q /= 10) { *b++ = (char)('0' + fr / (uint32_t)q % 10); }
  }
  *b = 0;
  return b;
}
char *fmt_hex(char *b, uint32_t v, int digits) {
  for (int i = digits - 1; i >= 0; i--) { b[i] = "0123456789ABCDEF"[v & 15]; v >>= 4; }
  b[digits] = 0;
  return b + digits;
}
