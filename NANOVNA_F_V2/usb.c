/*
 * DipStick for the NanoVNA-F V3: a USB serial port, so the screen can be sent to a computer.
 * Written from scratch for this board. GPL v3 or later, like DipStick.
 *
 * What is known, all from the stock firmware (App v0.6.0):
 *   Controller  the processor's full-speed device controller at 0x40005C00, packet memory at
 *               0x40006000 (one 16-bit word every four bytes), interrupt 20
 *   Clock       48 MHz = the 168 MHz clock / 3.5: bit 27 of the clock configuration register (an
 *               Artery addition), which the stock firmware sets too. The stock firmware also
 *               switches on the processor's own 48 MHz oscillator for USB; that is left as the
 *               bootloader set it.
 *   D+ pull-up  inside the processor, on once the controller is: the stock firmware's "connect"
 *               routine is empty
 *
 * The computer sees a serial port (CDC ACM). Everything the computer asks is answered in the
 * interrupt. Lines it sends are kept for the main program (usb_command), which answers with
 * usb_send from places where the screen is complete.
 */
#include <string.h>
#include "hw.h"
#include "usb.h"

#define RCC_CFGR_    REG(0x40021004)
#define RCC_APB1ENR_ REG(0x4002101C)
#define IWDG_KR_     REG(0x40003000)
#define NVIC_ISER0   REG(0xE000E100)
#define NVIC_ICER0   REG(0xE000E180)
#define USB_IRQ      20
#define U16(a)       (*(volatile uint16_t *)(a))
#define USB_EP(n)    U16(0x40005C00u + 4u * (n))
#define USB_CNTR     U16(0x40005C40u)
#define USB_ISTR     U16(0x40005C44u)
#define USB_DADDR    U16(0x40005C4Cu)
#define USB_BTABLE   U16(0x40005C50u)
#define PMA(off)     U16(0x40006000u + 2u * (off))   /* off = byte offset in the packet memory, even */

#define IS_CTR     0x8000u
#define IS_RESET   0x0400u
/* Endpoint register. The status and toggle bits flip when a 1 is written; the two "transfer done"
   flags clear when a 0 is written and stay when a 1 is. */
#define EP_CTR_RX  0x8000u
#define EP_DTOG_RX 0x4000u
#define EP_STAT_RX 0x3000u
#define EP_SETUP   0x0800u
#define EP_KEEP    0x070Fu                           /* type and address: written back as read */
#define EP_CTR_TX  0x0080u
#define EP_DTOG_TX 0x0040u
#define EP_STAT_TX 0x0030u
#define RX_STALL   0x1000u
#define RX_VALID   0x3000u
#define TX_STALL   0x0010u
#define TX_NAK     0x0020u
#define TX_VALID   0x0030u
#define T_BULK      0x0000u
#define T_CONTROL   0x0200u
#define T_INTERRUPT 0x0600u

/* Packet memory: the table of buffers (8 bytes an endpoint) and then the buffers */
#define BUF_EP0_TX 0x40
#define BUF_EP0_RX 0x80
#define BUF_EP1_TX 0xC0
#define BUF_EP1_RX 0x100
#define BUF_EP2_TX 0x140
#define PKT 64

static const uint8_t dev_desc[18] = {
  18, 1, 0x00, 0x02, 2, 0, 0, PKT,
  0x83, 0x04, 0x40, 0x57,                            /* 0483:5740, the serial port ID every NanoVNA uses */
  0x07, 0x00, 1, 2, 0, 1,
};
static const uint8_t cfg_desc[67] = {
  9, 2, 67, 0, 2, 1, 0, 0xC0, 50,
  9, 4, 0, 0, 1, 2, 2, 1, 0,                         /* interface 0: control */
  5, 0x24, 0, 0x10, 0x01,
  5, 0x24, 1, 0, 1,
  4, 0x24, 2, 2,
  5, 0x24, 6, 0, 1,
  7, 5, 0x82, 3, 8, 0, 255,                          /* its notification endpoint (never used) */
  9, 4, 1, 0, 2, 0x0A, 0, 0, 0,                      /* interface 1: data */
  7, 5, 0x01, 2, PKT, 0, 0,
  7, 5, 0x81, 2, PKT, 0, 0,
};
static const uint8_t line_coding[7] = {0x00, 0xC2, 0x01, 0x00, 0, 0, 8};   /* 115200 8N1; ignored */
static const uint8_t zero[2];

static struct {
  const uint8_t *tx;                                 /* the rest of an answer on endpoint 0 */
  uint16_t left;
  uint8_t more, zlp;
  uint8_t addr;                                      /* address to take once the answer has gone */
  uint8_t out;                                       /* the computer is about to send data on endpoint 0 */
  uint8_t config;
} c;
static volatile uint8_t tx_busy, cmd_ready;
static volatile uint8_t resets;                      /* bus resets since the main program last looked */
static uint8_t progress = 0xFF;
static uint8_t sbuf[2 + 2 * 24];
static char line[40], cmd[40];
static uint8_t line_n;

static void pma_write(uint16_t off, const uint8_t *p, uint16_t n) {
  for (uint16_t i = 0; i < n; i += 2) PMA(off + i) = (uint16_t)(p[i] | (i + 1 < n ? p[i + 1] << 8 : 0));
}
static void pma_read(uint16_t off, uint8_t *p, uint16_t n) {
  for (uint16_t i = 0; i < n; i += 2) {
    uint16_t w = PMA(off + i);
    p[i] = (uint8_t)w;
    if (i + 1 < n) p[i + 1] = (uint8_t)(w >> 8);
  }
}
static void ep_set(int n, uint16_t mask, uint16_t want) {       /* bring status or toggle bits to "want" */
  uint16_t v = USB_EP(n);
  USB_EP(n) = (uint16_t)((v & EP_KEEP) | EP_CTR_RX | EP_CTR_TX | ((v ^ want) & mask));
}
static void ep_done(int n, uint16_t flags) {                    /* clear "transfer done" flags */
  USB_EP(n) = (uint16_t)((USB_EP(n) & EP_KEEP) | ((EP_CTR_RX | EP_CTR_TX) & ~flags));
}
static void ep_open(int n, uint16_t type, uint16_t stat) {
  uint16_t v = USB_EP(n);
  USB_EP(n) = (uint16_t)(type | (uint16_t)n | ((v ^ stat) & (EP_STAT_RX | EP_STAT_TX | EP_DTOG_RX | EP_DTOG_TX)));
}

static void bus_reset(void) {
  memset(&c, 0, sizeof c);
  tx_busy = 0; line_n = 0;
  USB_BTABLE = 0;
  PMA(0) = BUF_EP0_TX; PMA(2) = 0; PMA(4) = BUF_EP0_RX; PMA(6) = 0x8400;     /* 0x8400 = room for 64 bytes */
  PMA(8) = BUF_EP1_TX; PMA(10) = 0; PMA(12) = BUF_EP1_RX; PMA(14) = 0x8400;
  PMA(16) = BUF_EP2_TX; PMA(18) = 0;
  ep_open(0, T_CONTROL, RX_VALID | TX_NAK);
  USB_DADDR = 0x80;                                              /* answer at address 0 */
  progress |= 1;
}

static uint16_t string_desc(int i) {
  static const char *const s[2] = {"DipStick", "NanoVNA-F V3 DipStick"};
  uint16_t n = 2;
  if (i == 0) { sbuf[2] = 0x09; sbuf[3] = 0x04; n = 4; }         /* language: US English */
  else for (const char *p = s[i - 1]; *p; p++) { sbuf[n++] = (uint8_t)*p; sbuf[n++] = 0; }
  sbuf[0] = (uint8_t)n; sbuf[1] = 3;
  return n;
}

static void ep0_in(void) {                                       /* the next packet of an answer */
  uint16_t n = c.left > PKT ? PKT : c.left;
  pma_write(BUF_EP0_TX, c.tx, n);
  PMA(2) = n;
  c.tx += n; c.left -= n;
  c.more = c.left || (n == PKT && c.zlp);
  ep_set(0, EP_STAT_TX, TX_VALID);
}
/* Answer a request with up to "asked" bytes; none at all is the plain "done" */
static void ep0_answer(const uint8_t *d, uint16_t len, uint16_t asked) {
  if (len > asked) len = asked;
  c.tx = d; c.left = len; c.zlp = len < asked;                   /* a short answer that fills its last packet ends with an empty one */
  ep0_in();
  ep_set(0, EP_STAT_RX, RX_VALID);                               /* for the computer's "received" */
}

static void ep0_setup(const uint8_t *s) {
  uint16_t len = (uint16_t)(s[6] | s[7] << 8);
  c.more = 0; c.out = 0;
  progress |= 2;
  switch (s[0] << 8 | s[1]) {                                    /* who it is for, and what */
    case 0x8006:                                                 /* send a descriptor */
      if (s[3] == 1) { ep0_answer(dev_desc, sizeof dev_desc, len); return; }
      if (s[3] == 2) { ep0_answer(cfg_desc, sizeof cfg_desc, len); return; }
      if (s[3] == 3 && s[2] <= 2) { ep0_answer(sbuf, string_desc(s[2]), len); return; }
      break;
    case 0x0005:                                                 /* take an address, after the answer */
      c.addr = (uint8_t)(0x80 | (s[2] & 0x7F));
      ep0_answer(zero, 0, 0);
      return;
    case 0x0009:                                                 /* set up the port */
      c.config = s[2];
      tx_busy = 0;
      ep_open(1, T_BULK, RX_VALID | TX_NAK);
      ep_open(2, T_INTERRUPT, TX_NAK);
      if (c.config) progress |= 8;
      ep0_answer(zero, 0, 0);
      return;
    case 0x8008: ep0_answer(&c.config, 1, len); return;
    case 0x8000: case 0x8100: case 0x8200: ep0_answer(zero, 2, len); return;   /* status: nothing set */
    case 0x810A: ep0_answer(zero, 1, len); return;
    case 0x0201:                                                 /* an endpoint is to start afresh */
      if ((s[4] & 0x7F) == 1) {
        if (s[4] & 0x80) { ep_set(1, EP_DTOG_TX | EP_STAT_TX, TX_NAK); tx_busy = 0; }
        else ep_set(1, EP_DTOG_RX | EP_STAT_RX, RX_VALID);
      }
      ep0_answer(zero, 0, 0);
      return;
    case 0x0001: case 0x0003: case 0x010B:                       /* features, alternate setting: nothing to do */
    case 0x2122: case 0x2123:                                    /* serial control lines, break: nothing to do */
      ep0_answer(zero, 0, 0);
      return;
    case 0x2120:                                                 /* serial speed: taken and ignored */
      if (!len) { ep0_answer(zero, 0, 0); return; }
      c.out = 1;
      ep_set(0, EP_STAT_RX, RX_VALID);
      return;
    case 0xA121: ep0_answer(line_coding, sizeof line_coding, len); return;
  }
  ep_set(0, EP_STAT_RX | EP_STAT_TX, RX_STALL | TX_STALL);       /* not something this port does */
}

static void ep0_event(uint16_t v) {
  if (v & EP_CTR_TX) {
    ep_done(0, EP_CTR_TX);
    if (c.addr) { USB_DADDR = c.addr; c.addr = 0; progress |= 4; }
    if (c.more) ep0_in();
  }
  if (v & EP_CTR_RX) {
    if (v & EP_SETUP) {
      uint8_t s[8];
      pma_read(BUF_EP0_RX, s, 8);
      ep_done(0, EP_CTR_RX);
      ep0_setup(s);
    } else {
      ep_done(0, EP_CTR_RX);
      c.more = 0;
      if (c.out) { c.out = 0; ep0_answer(zero, 0, 0); }          /* the data of a request: taken, "done" */
      else ep_set(0, EP_STAT_RX, RX_VALID);                      /* the computer's "received" */
    }
  }
}

static void ep1_event(uint16_t v) {
  if (v & EP_CTR_TX) { ep_done(1, EP_CTR_TX); tx_busy = 0; }
  if (v & EP_CTR_RX) {
    uint8_t b[PKT];
    uint16_t n = PMA(14) & 0x3FFu;
    if (n > PKT) n = PKT;
    pma_read(BUF_EP1_RX, b, n);
    for (uint16_t i = 0; i < n; i++) {
      if (b[i] == '\r' || b[i] == '\n') {
        if (line_n && !cmd_ready) { memcpy(cmd, line, line_n); cmd[line_n] = 0; cmd_ready = 1; }
        line_n = 0;
      } else if (line_n < sizeof line - 1) line[line_n++] = (char)b[i];
    }
    ep_done(1, EP_CTR_RX);
    ep_set(1, EP_STAT_RX, RX_VALID);
  }
}

void usb_isr(void) {
  for (;;) {
    uint16_t is = USB_ISTR & USB_CNTR;               /* the two interrupts that are on (same bits in both registers) */
    if (is & IS_RESET) {
      USB_ISTR = (uint16_t)~IS_RESET;
      bus_reset();
      /* A bus held in reset must never stop the main program: after this many in a row the reset
         interrupt stays off until the main program has had a turn (usb_command). */
      if (++resets > 64) { USB_CNTR = IS_CTR; return; }
    } else if (is & IS_CTR) {
      is = USB_ISTR;
      int n = is & 15;
      uint16_t v = USB_EP(n);
      if (n == 0) ep0_event(v);
      else if (n == 1) ep1_event(v);
      else ep_done(n, EP_CTR_RX | EP_CTR_TX);
    } else break;
  }
}

void usb_init(void) {
  if (cpu_hz != 168000000u) return;                  /* the 48 MHz comes from the 168 MHz clock only */
  RCC_CFGR_ |= 1u << 27;                             /* USB clock = 168 MHz / 3.5 */
  RCC_APB1ENR_ |= 1u << 23;
  USB_CNTR = 1;                                      /* powered, held in reset */
  delay_ms(2);
  USB_CNTR = 0;
  USB_ISTR = 0;
  USB_BTABLE = 0;
  progress = 0;
  USB_CNTR = IS_CTR | IS_RESET;                      /* interrupt on: a transfer done, a bus reset */
  NVIC_ISER0 = 1u << USB_IRQ;
}

uint8_t usb_progress(void) { return progress; }

int usb_command(char *buf, int size) {
  if (resets) { resets = 0; USB_CNTR = IS_CTR | IS_RESET; }
  if (!cmd_ready) return 0;
  strncpy(buf, cmd, (size_t)size - 1);
  buf[size - 1] = 0;
  cmd_ready = 0;
  return 1;
}

int usb_send(const void *data, uint32_t n) {
  static uint8_t gave_up;                                        /* waited a full second once: do not wait again */
  const uint8_t *p = data;
  if (!c.config) return 0;
  if (gave_up) {
    if (tx_busy) return 0;
    gave_up = 0;
  }
  do {
    uint16_t k = n > PKT ? PKT : (uint16_t)n;
    uint32_t t0 = now_ms();
    while (tx_busy) if (now_ms() - t0 > 1000u) { gave_up = 1; return 0; }   /* nobody is reading */
    IWDG_KR_ = 0xAAAA;
    pma_write(BUF_EP1_TX, p, k);
    PMA(10) = k;
    tx_busy = 1;
    NVIC_ICER0 = 1u << USB_IRQ;                                  /* the interrupt writes this register too */
    __asm volatile ("dsb\n isb");
    ep_set(1, EP_STAT_TX, TX_VALID);
    NVIC_ISER0 = 1u << USB_IRQ;
    p += k; n -= k;
  } while (n);
  return 1;
}
