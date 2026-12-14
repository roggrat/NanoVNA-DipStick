/*
 * DipStick for the NanoVNA-F V2 (SYSJOINT, 4.3 inch, 50 kHz - 3 GHz).
 *
 * The DipStick screens and analyzer (vna_modules/dt_*.c) are the same files the
 * NanoVNA-H4 build uses. On the H4 they sit on top of NanoVNA-D. This board has
 * no NanoVNA-D port, so this file supplies the part of it that DipStick needs,
 * under the same names: sweeps, the one-port calibration, storage, keys, touch,
 * the battery reading and the screen. Board details are in hw.c and rf.c.
 *
 * The calibration maths (cal_collect, cal_done, the error terms) follows
 * NanoVNA-D's main.c, by DiSlord, from the original NanoVNA by edy555.
 *
 * No interrupts and no RTOS: one loop sweeps, reads the keys and draws.
 *
 * GPL v3 or later, same as NanoVNA-D.
 */
#include <stdint.h>
#include <stdbool.h>
#include <stddef.h>
#include <string.h>
#include <math.h>
#include <stdlib.h>
#include "hw.h"
#include "rf.h"
#include "dt_gfx.h"

//------------------------------------------------------------------------------
// The NanoVNA-D names DipStick is written against
//------------------------------------------------------------------------------
#ifdef DT_FV3
typedef uint64_t freq_t;                    // the F V3 goes to 6.3 GHz: past what 32 bits hold
#else
typedef uint32_t freq_t;
#endif
typedef uint32_t systime_t;
#define SWEEP_POINTS_MAX 201
#define SWEEP_POINTS_MIN 21
#ifdef DT_FV3
#define SAVEAREA_MAX 7                      // six calibration ranges and "this band only"
#else
#define SAVEAREA_MAX 5
#endif
#define TRACES_MAX 4
#define LCD_WIDTH 480                       // the layout grid on its side: touch_position() answers in this
#define LCD_HEIGHT 320
#define SPI_BUFFER_SIZE (480 * 16)          // drawing band: 16 rows of real pixels
#define FREQUENCY_MIN 50000U
#ifdef DT_F1
#define FREQUENCY_MAX 1300000000U   // original NanoVNA-F: Si5351 harmonics
#elif defined(DT_FV3)
#define FREQUENCY_MAX 6300000000ULL // the range the F V3's stock firmware offers
#else
#define FREQUENCY_MAX 3000000000U
#endif
#define INFINITY_F INFINITY
#define vna_isinff(x) isinf(x)
#define vna_sqrtf(x) sqrtf(x)
#define vna_atan2f atan2f
#define VNA_PI 3.14159265358979323846f
#define vna_log10f_x_10(x) (10.0f * log10f(x))
#define MS2ST(ms) ((systime_t)(ms))
#define __DT_ANALYZER__
#define __DT_UI__
#define VNA_MODE(x) 0
#define DT_LOG(...) do {} while (0)

enum { ST_START, ST_STOP, ST_CENTER, ST_SPAN, ST_CW };
enum { TRC_LOGMAG = 0, TRC_SMITH = 3, TRC_SWR = 6, TRC_R = 9, TRC_X = 10 };
#define MEASURE_NONE 0
#define MEASURE_DT_ANALYZER 7
#define MEASURE_UPD_SWEEP 1
#define CAL_LOAD 0
#define CAL_OPEN 1
#define CAL_SHORT 2
#define CAL_THRU 3
#define CAL_ISOLN 4
#define ETERM_ED 0                          // directivity, kept where LOAD was read
#define ETERM_ES 1                          // source match, where OPEN was
#define ETERM_ER 2                          // reflection tracking, where SHORT was
#define CALSTAT_LOAD  0x001
#define CALSTAT_OPEN  0x002
#define CALSTAT_SHORT 0x004
#define CALSTAT_THRU  0x008
#define CALSTAT_ISOLN 0x010
#define CALSTAT_ED    CALSTAT_LOAD
#define CALSTAT_ES    0x020
#define CALSTAT_ER    0x040
#define CALSTAT_ET    0x080
#define CALSTAT_APPLY 0x100
#define REDRAW_PLOT 0x01
#define REDRAW_ALL  0x02
#define REDRAW_BATTERY 0x04
#define UI_NORMAL 0
#define OP_NONE  0
#define OP_LEVER 1
#define OP_TOUCH 2
#define EVT_BUTTON_SINGLE_CLICK 0x01
#define EVT_BUTTON_DOWN_LONG    0x04
#define EVT_UP   0x10
#define EVT_DOWN 0x20
#define EVT_TOUCH_NONE     0
#define EVT_TOUCH_DOWN     1
#define EVT_TOUCH_PRESSED  2
#define EVT_TOUCH_RELEASED 3
#define BUTTON_UP   1
#define BUTTON_DOWN 2
#define BUTTON_PUSH 4

// Bands, modes and results: as in nanovna.h
typedef struct { freq_t lo, hi; const char *name; } dt_band_t;
#ifdef DT_FV3
#define DT_BAND_COUNT     43   // the 26 below, then Wi-Fi and microwave, LTE, then LF and MF
#define DT_BAND_UW_FIRST   26
#define DT_BAND_LTE_FIRST  31
#define DT_BAND_LF_FIRST   41
#else
#define DT_BAND_COUNT     26   // with ADS-B 978 and 1090
#endif
#define DT_BAND_HF_FIRST    0
#define DT_BAND_VU_FIRST   10
#define DT_BAND_LORA_FIRST 16
#define DT_BAND_SVC_FIRST  19
enum { DT_MODE_BAND = 0, DT_MODE_CW, DT_MODE_DIGI, DT_MODE_SSB, DT_MODE_AM, DT_MODE_FM, DT_MODE_COUNT };
enum { DT_ITU_R1 = 1, DT_ITU_R2 = 2, DT_ITU_R3 = 3 };
typedef struct { uint8_t flags, stamp; float swr, r, x; freq_t f_dip, bw_lo, bw_hi; } dt_result_t;
extern const dt_band_t dt_bands[DT_BAND_COUNT];
extern int8_t dt_mode;
extern int8_t dt_itu;
freq_t dt_band_lo(int b);
freq_t dt_band_hi(int b);
freq_t dt_band_center(int b);
void dt_mode_apply(void);
void dt_itu_apply(int region);
typedef struct { uint8_t flags; float delay; float loss_lo, loss_hi; freq_t f_lo, f_hi; } dt_cable_t;
#define DT_CABLE_VALID   0x01
#define DT_CABLE_SHORT   0x02
#define DT_CABLE_LOADED  0x04
#define DT_CABLE_ALIAS   0x08
#define DT_CFG_FLAGS_RAW  config._reserved[1]
#define DT_FLAG_Z75       0x10
#define DT_CAL_IMPORTED 0xD1
#define DT_CAL_FROM_SD  0xD2
#define DT_CAL_STARTER  0xD3
float dt_port_z(void);

//------------------------------------------------------------------------------
// What is kept in flash (addresses in hw.h, clear of the stock firmware's own data)
//------------------------------------------------------------------------------
#define FV2_MAGIC      0x44543246u                  // "F2TD"
#define CONFIG_ADDR    (FLASH2_BASE)                // 1 sector
#define RESULTS_ADDR   (FLASH2_BASE + 0x0800u)      // 1 sector: saved results
#ifdef DT_FV3
// F V3: seven calibrations have to fit under the stock firmware's settings at 0x08048000. One port
// needs three of the five tables (LOAD, OPEN, SHORT, which become the three error terms), and
// three fit three sectors. Frequencies are 64 bits wide here, so these records get their own mark:
// one saved by an earlier build is not read as if it were laid out this way.
#define CAL_TABLES     3
#define SLOT_SIZE      0x1800u
#define CAL_MAGIC      0x44543347u                  // "G3TD"
#else
#define CAL_TABLES     5
#define SLOT_SIZE      0x2000u                      // 4 sectors a calibration
#define CAL_MAGIC      FV2_MAGIC
#endif
#define SLOT_ADDR(i)   (FLASH2_BASE + 0x1000u + (uint32_t)(i) * SLOT_SIZE)
#define DT_RESULTS_SIZE 0x800

typedef struct {
  uint32_t magic;
  freq_t _cal_frequency0, _cal_frequency1, _frequency0, _frequency1;
  uint16_t _cal_status, _sweep_points, _cal_sweep_points;
  uint8_t _reserved, _spare;
  float _cal_data[CAL_TABLES][SWEEP_POINTS_MAX][2];
  uint32_t checksum;
} properties_t;
_Static_assert(sizeof(properties_t) <= SLOT_SIZE, "a calibration fits its sectors");
_Static_assert(0x1000u + SAVEAREA_MAX * SLOT_SIZE <= FLASH2_SIZE, "the calibrations fit the space kept for them");

typedef struct {
  uint32_t magic;
  uint8_t _reserved[4];                             // DipStick's own settings (theme, flags, band)
  uint8_t _brightness, _band_mode;
  uint8_t touch_ok, _spare;
  int32_t touch[5];                                 // axes swapped, then x and y: reading at the first target, change to the next
  uint32_t checksum;
} config_t;

static properties_t current_props;
static config_t config = {FV2_MAGIC, {0}, 70, 0, 0, 0, {0}, 0};
#define frequency0       current_props._frequency0
#define frequency1       current_props._frequency1
#define sweep_points     current_props._sweep_points
#define cal_frequency0   current_props._cal_frequency0
#define cal_frequency1   current_props._cal_frequency1
#define cal_sweep_points current_props._cal_sweep_points
#define cal_status       current_props._cal_status
#define cal_data         current_props._cal_data

static float measured[2][SWEEP_POINTS_MAX][2];
static struct { bool enabled; int type; } trace[TRACES_MAX];
static int ui_mode = UI_NORMAL;
static uint16_t operation_requested, redraw_request, last_button;
static systime_t last_button_down_ticks;
static uint16_t spi_buffer[SPI_BUFFER_SIZE];

static uint32_t checksum(const void *p, uint32_t len) {
  const uint32_t *w = (const uint32_t *)p;
  uint32_t v = 0;
  for (uint32_t i = 0; i < len / 4; i++) v = ((v << 5) | (v >> 27)) + w[i];
  return v;
}

static int config_save(void) {
  config.magic = FV2_MAGIC;
  config.checksum = checksum(&config, offsetof(config_t, checksum));
  return flash2_erase(CONFIG_ADDR, FLASH2_SECTOR) && flash2_write(CONFIG_ADDR, &config, sizeof config) ? 0 : -1;
}
static void config_load(void) {
  const config_t *c = (const config_t *)CONFIG_ADDR;
  if (c->magic == FV2_MAGIC && c->checksum == checksum(c, offsetof(config_t, checksum))) config = *c;
}

static const properties_t *get_properties(int id) {
  if (id < 0 || id >= SAVEAREA_MAX) return NULL;
  const properties_t *p = (const properties_t *)SLOT_ADDR(id);
  if (p->magic != CAL_MAGIC || p->checksum != checksum(p, offsetof(properties_t, checksum))) return NULL;
  return p;
}
static bool caldata_verify(int id) { return get_properties(id) != NULL; }
static int caldata_save(int id) {
  if (id < 0 || id >= SAVEAREA_MAX) return -1;
  current_props.magic = CAL_MAGIC;
  current_props.checksum = checksum(&current_props, offsetof(properties_t, checksum));
  return flash2_erase(SLOT_ADDR(id), SLOT_SIZE) && flash2_write(SLOT_ADDR(id), &current_props, sizeof current_props) ? 0 : -1;
}
static int load_properties(int id) {
  const properties_t *p = get_properties(id);
  if (!p) return -1;
  current_props = *p;
  return 0;
}
static int dt_import_old_cal(void) { return 0; }    // nothing from another firmware to bring in

static void dt_results_write(const void *buf) {
  if (flash2_erase(RESULTS_ADDR, FLASH2_SECTOR)) flash2_write(RESULTS_ADDR, buf, DT_RESULTS_SIZE);
}
#define DT_SAVED_AREA ((const dt_saved_t *)RESULTS_ADDR)
#define DT_SAVED_WRITE(buf) dt_results_write(buf)

//------------------------------------------------------------------------------
// Time
//------------------------------------------------------------------------------
static systime_t chVTGetSystemTimeX(void) { return now_ms(); }
#ifdef DT_FV3
static void usb_task(int top);              // a command from the computer, if one is waiting (further down)
#endif
static void chThdSleepMilliseconds(int ms) {
#ifdef DT_FV3
  usb_task(0);                              // every screen waits here, with its picture complete
#endif
  uint32_t t = now_ms();
  // the turn count is a backstop (about twice as long), so a stopped timer could never hang the unit
  for (uint32_t turns = (uint32_t)ms * 500u + 500u; turns && now_ms() - t < (uint32_t)ms; turns--) spin(200);
}

//------------------------------------------------------------------------------
// Sweep and calibration
//------------------------------------------------------------------------------
#ifdef DT_F1                                // original NanoVNA-F: codec frames at 48 kHz, whole milliseconds
#define NSAMP_SWEEP 96u                     // 2 ms a reading
#define NSAMP_CAL   384u                    // 8 ms a reading while calibrating
#elif defined(DT_FV2_REVC)                  // half the sample rate
#define NSAMP_SWEEP 450u                    // 0.6 ms a reading
#define NSAMP_CAL   1500u                   // 2 ms a reading while calibrating
#else
#define NSAMP_SWEEP 900u
#define NSAMP_CAL   3000u
#endif
static uint32_t sweep_nsamp = NSAMP_SWEEP;
static void input_poll(void);

static freq_t getFrequency(int i) {
  int n = sweep_points > 1 ? sweep_points - 1 : 1;
  return frequency0 + (freq_t)((uint64_t)(frequency1 - frequency0) * (uint32_t)i / (uint32_t)n);
}
static freq_t getFrequencyStep(void) { return sweep_points > 1 ? (frequency1 - frequency0) / (sweep_points - 1) : 0; }
static freq_t get_sweep_frequency(int t) {
  return t == ST_CENTER ? frequency0 / 2 + frequency1 / 2 : t == ST_START ? frequency0 : t == ST_SPAN ? frequency1 - frequency0 : frequency1;
}
static void set_sweep_points(int n) {
  if (n < SWEEP_POINTS_MIN) n = SWEEP_POINTS_MIN;
  if (n > SWEEP_POINTS_MAX) n = SWEEP_POINTS_MAX;
  sweep_points = (uint16_t)n;
}
static void set_sweep_frequency(int t, freq_t f) {
  if (f < FREQUENCY_MIN) f = FREQUENCY_MIN;
  if (f > FREQUENCY_MAX) f = FREQUENCY_MAX;
  if (t == ST_CW) { frequency0 = frequency1 = f; return; }
  if (t == ST_START) { frequency0 = f; if (frequency1 < f) frequency1 = f; }
  else { frequency1 = f; if (frequency0 > f) frequency0 = f; }
}

// S11m' = S11m - Ed;  S11a = S11m' / (Er + Es S11m')
static void apply_error_term(float d[2], float c[3][2]) {
  float mr = d[0] - c[ETERM_ED][0], mi = d[1] - c[ETERM_ED][1];
  float er = c[ETERM_ER][0] + mr * c[ETERM_ES][0] - mi * c[ETERM_ES][1];
  float ei = c[ETERM_ER][1] + mr * c[ETERM_ES][1] + mi * c[ETERM_ES][0];
  float sq = er * er + ei * ei;
  if (sq <= 0) return;
  d[0] = (mr * er + mi * ei) / sq;
  d[1] = (mi * er - mr * ei) / sq;
}
// Error terms at f, from the stored calibration's own frequency grid
static void cal_interpolate(freq_t f, float c[3][2]) {
  int n = cal_sweep_points, i = 0;
  float t = 0;
  if (n < 2 || f <= cal_frequency0) i = 0;
  else if (f >= cal_frequency1) { i = n - 2; t = 1; }
  else {
    freq_t span = cal_frequency1 - cal_frequency0;
    uint64_t pos = (uint64_t)(f - cal_frequency0) * (uint32_t)(n - 1);
    i = (int)(pos / span);
    t = (float)(freq_t)(pos % span) / (float)span;
    if (i > n - 2) { i = n - 2; t = 1; }
  }
  for (int k = 0; k < 3; k++)
    for (int j = 0; j < 2; j++) {
      float a = cal_data[k][i][j], b = n > 1 ? cal_data[k][i + 1][j] : a;
      c[k][j] = a + (b - a) * t;
    }
}

// One sweep into measured[0]. Returns false if a key or touch cut it short.
static bool sweep(bool break_on_operation) {
  int n = sweep_points;
  bool apply = (cal_status & CALSTAT_APPLY) != 0;
  bool same_grid = cal_frequency0 == frequency0 && cal_frequency1 == frequency1 && cal_sweep_points == n;
  for (int i = 0; i < n; i++) {
    freq_t f = getFrequency(i);
    cf_t g;
    rf_set_freq(f);
    rf_measure_s11(&g, sweep_nsamp);
    float d[2] = {g.re, g.im};
    if (apply) {
      float c[3][2];
      if (same_grid) memcpy(c, (float[3][2]){{cal_data[0][i][0], cal_data[0][i][1]}, {cal_data[1][i][0], cal_data[1][i][1]},
                                             {cal_data[2][i][0], cal_data[2][i][1]}}, sizeof c);
      else cal_interpolate(f, c);
      apply_error_term(d, c);
    }
    measured[0][i][0] = d[0]; measured[0][i][1] = d[1];
#ifdef DT_FV3
    usb_task(0);                            // between two points: nothing is being drawn
#endif
    if (break_on_operation) {
      input_poll();
      if (operation_requested) return false;
    }
  }
  return true;
}
static void dt_sweep_now(freq_t lo, freq_t hi, uint16_t points) {
  set_sweep_points(points);
  set_sweep_frequency(ST_START, lo);
  set_sweep_frequency(ST_STOP, hi);
  sweep(false);
}

static void eterm_set(int term, float re, float im) {
  for (int i = 0; i < sweep_points; i++) { cal_data[term][i][0] = re; cal_data[term][i][1] = im; }
}
// Es = (S11mo' + S11ms') / (S11mo' - S11ms'), with S11m' = S11m - Ed
static void eterm_calc_es(void) {
  for (int i = 0; i < sweep_points; i++) {
    float or_ = cal_data[CAL_OPEN][i][0] - cal_data[ETERM_ED][i][0], oi = cal_data[CAL_OPEN][i][1] - cal_data[ETERM_ED][i][1];
    float sr = cal_data[CAL_SHORT][i][0] - cal_data[ETERM_ED][i][0], si = cal_data[CAL_SHORT][i][1] - cal_data[ETERM_ED][i][1];
    float nr = sr + or_, ni = si + oi, dr = or_ - sr, di = oi - si, d = dr * dr + di * di;
    if (d <= 0) d = 1e-12f;
    cal_data[ETERM_ES][i][0] = (nr * dr + ni * di) / d;
    cal_data[ETERM_ES][i][1] = (ni * dr - nr * di) / d;
  }
  cal_status &= ~CALSTAT_OPEN;
  cal_status |= CALSTAT_ES;
}
// Er = sign * (1 - sign * Es) * S11ms'
static void eterm_calc_er(int sign) {
  for (int i = 0; i < sweep_points; i++) {
    float sr = cal_data[CAL_SHORT][i][0] - cal_data[ETERM_ED][i][0], si = cal_data[CAL_SHORT][i][1] - cal_data[ETERM_ED][i][1];
    float esr = cal_data[ETERM_ES][i][0], esi = cal_data[ETERM_ES][i][1];
    if (sign > 0) { esr = -esr; esi = -esi; }
    esr = 1 + esr;
    float err = esr * sr - esi * si, eri = esr * si + esi * sr;
    if (sign < 0) { err = -err; eri = -eri; }
    cal_data[ETERM_ER][i][0] = err;
    cal_data[ETERM_ER][i][1] = eri;
  }
  cal_status &= ~CALSTAT_SHORT;
  cal_status |= CALSTAT_ER;
}
static void cal_collect(int type) {
  static const struct { uint16_t set, clr; } how[] = {
    [CAL_LOAD]  = {CALSTAT_LOAD,  (uint16_t)~(CALSTAT_APPLY)},
    [CAL_OPEN]  = {CALSTAT_OPEN,  (uint16_t)~(CALSTAT_ES | CALSTAT_ER | CALSTAT_APPLY)},
    [CAL_SHORT] = {CALSTAT_SHORT, (uint16_t)~(CALSTAT_ES | CALSTAT_ER | CALSTAT_APPLY)},
  };
  if (type < 0 || type > CAL_SHORT) return;            // one port: no THRU or ISOLATION here
  if (cal_frequency0 != frequency0 || cal_frequency1 != frequency1 || cal_sweep_points != sweep_points) {
    cal_status = 0;
    cal_frequency0 = frequency0; cal_frequency1 = frequency1; cal_sweep_points = sweep_points;
  }
  cal_status &= how[type].clr;
  cal_status |= how[type].set;
  sweep_nsamp = NSAMP_CAL;
  sweep(false);                                        // APPLY is off: raw readings
  sweep_nsamp = NSAMP_SWEEP;
  memcpy(cal_data[type], measured[0], sizeof measured[0]);
}
static void cal_done(void) {
  if (!(cal_status & CALSTAT_LOAD)) eterm_set(ETERM_ED, 0, 0);
  if ((cal_status & CALSTAT_SHORT) && (cal_status & CALSTAT_OPEN)) { eterm_calc_es(); eterm_calc_er(-1); }
  else if (cal_status & CALSTAT_OPEN) {
    memcpy(cal_data[CAL_SHORT], cal_data[CAL_OPEN], sizeof cal_data[0]);
    cal_status &= ~CALSTAT_OPEN;
    eterm_set(ETERM_ES, 0, 0); eterm_calc_er(1);
  } else if (cal_status & CALSTAT_SHORT) { eterm_set(ETERM_ES, 0, 0); eterm_calc_er(-1); }
  cal_status |= CALSTAT_APPLY;
}

// Readouts the analyzer asks the firmware for
static float linear(const float *v) { return sqrtf(v[0] * v[0] + v[1] * v[1]); }
static inline void vna_sincosf(float a, float *sn, float *cs) { a *= 2 * VNA_PI; *sn = sinf(a); *cs = cosf(a); }
static void dt_rereference(const float *v, float *o);   // in dt_analyzer.c
static float swr(int i, const float *v) {
  (void)i;
  float g[2]; dt_rereference(v, g);
  float x = linear(g);
  return x > 0.99f ? INFINITY : (1 + x) / (1 - x);
}
// Z = 50 (1 + G) / (1 - G)
static void z_of(const float *v, float *r, float *x) {
  float dr = 1 - v[0], di = -v[1], d = dr * dr + di * di;
  if (d < 1e-12f) d = 1e-12f;
  *r = 50 * ((1 + v[0]) * dr + v[1] * di) / d;
  *x = 50 * (v[1] * dr - (1 + v[0]) * di) / d;
}
static float resistance(int i, const float *v) { (void)i; float r, x; z_of(v, &r, &x); return r; }
static float reactance(int i, const float *v)  { (void)i; float r, x; z_of(v, &r, &x); return x; }

// Parts of NanoVNA-D that have nothing to do here
static void set_trace_type(int t, int ty, int ch) { (void)ch; trace[t].type = ty; }
static void set_trace_enable(int t, bool e) { trace[t].enabled = e; }
static void plot_set_measure_mode(int m) { (void)m; }
static void request_to_redraw(int f) { redraw_request |= (uint16_t)f; }
static void si5351_set_band_mode(uint16_t t) { (void)t; }
static void lcd_set_rotation(uint8_t r) { (void)r; }
static void lcd_set_flip(bool f) { (void)f; }
static void lcd_setBrightness(int b) { (void)b; }        // backlight is simply on for now
static void ui_mode_normal(void) { ui_mode = UI_NORMAL; }

//------------------------------------------------------------------------------
// Battery, screen
//------------------------------------------------------------------------------
static int adc_vbat_read(void) {
  static uint32_t next; static int mv;
  uint32_t t = now_ms();
  if (!mv || (int32_t)(t - next) >= 0) { mv = bat_pin_mv() * 2; next = t + 2000; }   // PC0 sees half the battery
  return mv;
}

// The layout is 480 x 798 real pixels on a 480 x 800 panel: centred, the edge colours carried into the one-line margins
#define UI_Y0 ((LCD_H - DT_DH) / 2)
static uint16_t unswap(uint16_t v) { return (uint16_t)((v >> 8) | (v << 8)); }
static void lcd_bulk(int x, int y, int w, int h) {
  if (y == 0) fill(0, 0, LCD_W, UI_Y0, unswap(spi_buffer[w - 1]));      // top right: the status bar's own colour
  lcd_blit_swapped(x, UI_Y0 + y, w, h, spi_buffer);
  if (y + h >= DT_DH) fill(0, UI_Y0 + DT_DH, LCD_W, LCD_H - UI_Y0 - DT_DH, unswap(spi_buffer[w * h - 1]));
}

//------------------------------------------------------------------------------
// Keys. Left, middle and right become the jog's up, push and down.
//------------------------------------------------------------------------------
#define KEY_DEBOUNCE_MS 20
#define KEY_LONG_MS     500
#ifdef DT_FV3
// A key or a touch sent by the computer (the commands are further down). Each stays down until the
// screen has read it, so one sent while the unit is busy is not lost, and lets go by itself if no
// screen ever does.
static uint8_t usb_key, usb_key_seen, usb_touch;    // usb_touch: 1 down, 2 to be let go once it has been read
static uint16_t usb_key_hold;
static uint32_t usb_key_until, usb_touch_until;
static int usb_touch_x, usb_touch_y;
static int usb_touch_on(void) {
  if (usb_touch && (int32_t)(now_ms() - usb_touch_until) >= 0) usb_touch = 0;
  return usb_touch;
}
#endif
static int get_buttons(void) {
  int b = buttons();
  int r = (b & BTN_LEFT ? BUTTON_DOWN : 0) | (b & BTN_RIGHT ? BUTTON_UP : 0) | (b & BTN_MID ? BUTTON_PUSH : 0);
#ifdef DT_FV3
  if (usb_key) {
    if ((int32_t)(now_ms() - usb_key_until) >= 0) usb_key = 0;
    else r |= usb_key;
  }
#endif
  return r;
}
// A fresh press of each key since the last call
static uint16_t btn_check(void) {
  uint32_t now = now_ms();
  if (now - last_button_down_ticks < KEY_DEBOUNCE_MS) return 0;
  int cur = get_buttons(), down = cur & ~last_button;
  uint16_t st = 0;
#ifdef DT_FV3
  if ((cur & usb_key) && !usb_key_seen) { usb_key_seen = 1; usb_key_until = now + usb_key_hold; }
#endif
  if (cur != last_button) last_button_down_ticks = now;
  last_button = (uint16_t)cur;
  if (down & BUTTON_PUSH) st |= EVT_BUTTON_SINGLE_CLICK;
  if (down & BUTTON_UP) st |= EVT_UP;
  if (down & BUTTON_DOWN) st |= EVT_DOWN;
  return st;
}
// After a push: a click when it is let go, or "long" once it has been held half a second
static uint16_t btn_wait_release(void) {
  uint32_t t0 = now_ms();
  for (;;) {
    chThdSleepMilliseconds(5);
    if (!(get_buttons() & BUTTON_PUSH)) { last_button &= (uint16_t)~BUTTON_PUSH; last_button_down_ticks = now_ms(); return EVT_BUTTON_SINGLE_CLICK; }
    if (now_ms() - t0 >= KEY_LONG_MS) return EVT_BUTTON_DOWN_LONG;
  }
}

//------------------------------------------------------------------------------
// Touch
//------------------------------------------------------------------------------
#define TC_X0 60                            // calibration targets, real pixels
#define TC_X1 420
#define TC_Y0 150
#define TC_Y1 650
static int touch_down, touch_px, touch_py;  // last position, real pixels

static int touch_sample(void) {
  int rx, ry;
#ifdef DT_FV3
  if (usb_touch_on()) {
    if (usb_touch == 2 && touch_down) { usb_touch = 0; return 0; }
    touch_px = usb_touch_x; touch_py = usb_touch_y;
    return 1;
  }
#endif
  if (!config.touch_ok || !touch_raw(&rx, &ry)) return 0;
  int a = config.touch[0] ? ry : rx, b = config.touch[0] ? rx : ry;
  touch_px = TC_X0 + (a - config.touch[1]) * (TC_X1 - TC_X0) / config.touch[2];
  touch_py = TC_Y0 + (b - config.touch[3]) * (TC_Y1 - TC_Y0) / config.touch[4];
  return 1;
}
static bool dt_console_waiting(void) { return false; }   // this port has no console
static int touch_check(void) {
  int now = touch_sample();
  if (now && !touch_down) {                 // two readings that agree, so a glitch is not a tap
    int x = touch_px, y = touch_py;
    chThdSleepMilliseconds(3);
    if (!touch_sample() || abs(touch_px - x) > 24 || abs(touch_py - y) > 24) return EVT_TOUCH_NONE;
    touch_down = 1;
    return EVT_TOUCH_PRESSED;
  }
  if (!now && touch_down) { touch_down = 0; return EVT_TOUCH_RELEASED; }
  return now ? EVT_TOUCH_DOWN : EVT_TOUCH_NONE;
}
// DipStick wants the position on the H4's landscape grid and turns it upright itself
static void touch_position(int *x, int *y) {
  int px = touch_px * 2 / DT_SCALE2, py = (touch_py - UI_Y0) * 2 / DT_SCALE2;   // layout pixels, portrait
  if (px < 0) px = 0;
  if (px > 319) px = 319;
  if (py < 0) py = 0;
  if (py > DT_H - 1) py = DT_H - 1;
  *x = py;
  *y = LCD_HEIGHT - 1 - px;
}

static void cross(int x, int y, uint16_t c) { fill(x - 24, y - 2, 49, 5, c); fill(x - 2, y - 24, 5, 49, c); }
// Three targets: top left, top right, bottom left. Any key skips (touch stays off until it is done).
static void ui_touch_cal_exec(void) {
  static const int16_t tx[3] = {TC_X0, TC_X1, TC_X0}, ty[3] = {TC_Y0, TC_Y0, TC_Y1};
  int raw[3][2];
  fill(0, 0, LCD_W, LCD_H, C_BG);
  text(LCD_W / 2, 300, &dt_font_big, C_ACCENT, C_BG, 1, "Touch calibration");
  text(LCD_W / 2, 350, &dt_font_body, C_TEXT, C_BG, 1, "Touch the centre of each yellow cross");
  text(LCD_W / 2, 380, &dt_font_body, C_TEXT, C_BG, 1, "with a fingernail or stylus.");
  text(LCD_W / 2, 430, &dt_font_body, C_MUTED, C_BG, 1, "Any key: skip (keys still work everything)");
  while (buttons()) chThdSleepMilliseconds(10);
  {
    // Opened by a tap on its Settings row: wait for that finger to lift, or the
    // first cross is taken from where the row was (a key still skips)
    int rx, ry;
    while (touch_raw(&rx, &ry) && !buttons()) chThdSleepMilliseconds(10);
    chThdSleepMilliseconds(150);
  }
  for (int s = 0; s < 3; s++) {
    cross(tx[s], ty[s], C_ACCENT);
    int held = 0, x = 0, y = 0;
    while (held < 8) {
      if (buttons()) { while (buttons()) chThdSleepMilliseconds(10); goto out; }
      int rx, ry;
      if (touch_raw(&rx, &ry)) {
        if (held && (abs(rx - x) > 120 || abs(ry - y) > 120)) held = 0;
        x = rx; y = ry; held++;
      } else held = 0;
      chThdSleepMilliseconds(8);
    }
    raw[s][0] = x; raw[s][1] = y;
    cross(tx[s], ty[s], C_GOOD);
    int rx, ry;
    while (touch_raw(&rx, &ry)) chThdSleepMilliseconds(10);
    chThdSleepMilliseconds(150);
  }
  {
    // which raw axis moved between the two top targets?
    int swap = abs(raw[1][0] - raw[0][0]) < abs(raw[1][1] - raw[0][1]);
    int ux = swap ? 1 : 0, uy = swap ? 0 : 1;
    int bx = raw[1][ux] - raw[0][ux], by = raw[2][uy] - raw[0][uy];
    if (abs(bx) > 400 && abs(by) > 400) {
      config.touch[0] = swap; config.touch[1] = raw[0][ux]; config.touch[2] = bx;
      config.touch[3] = raw[0][uy]; config.touch[4] = by;
      config.touch_ok = 1;
      config_save();
    }
  }
out:
  last_button = (uint16_t)get_buttons();
  last_button_down_ticks = now_ms();
  request_to_redraw(REDRAW_ALL);
}

static void input_poll(void) {
  int rx, ry;
  if (get_buttons() != last_button) operation_requested |= OP_LEVER;
  if (config.touch_ok && touch_raw(&rx, &ry)) operation_requested |= OP_TOUCH;
#ifdef DT_FV3
  if (usb_touch_on()) operation_requested |= OP_TOUCH;
#endif
}

//------------------------------------------------------------------------------
// The DipStick modules themselves
//------------------------------------------------------------------------------
bool dt_ui_active(void);
bool dt_ui_draw(uint16_t redraw);
void dt_ui_start(void);
void dt_ui_enter(void);
#include "../vna_modules/dt_analyzer.c"
#include "../vna_modules/dt_ui.c"
#include "callsign.c"

static void drive_sector(uint32_t sector, uint8_t *buf) { spi_flash_read(sector * 512u, buf, 512); }

//------------------------------------------------------------------------------
#define SCB_VTOR     REG(0xE000ED08)
#define SYST_CSR     REG(0xE000E010)
#define NVIC_ICER(n) REG(0xE000E180 + 4 * (n))
#define NVIC_ICPR(n) REG(0xE000E280 + 4 * (n))

static void stop(const char *a, const char *b) {
  fill(0, 0, LCD_W, LCD_H, C_BG);
  text(LCD_W / 2, 320, &dt_font_big, C_BAD, C_BG, 1, a);
  text(LCD_W / 2, 370, &dt_font_body, C_TEXT, C_BG, 1, b);
  text(LCD_W / 2, 440, &dt_font_body, C_MUTED, C_BG, 1, "To go back to stock: power on holding the middle button");
  text(LCD_W / 2, 466, &dt_font_body, C_MUTED, C_BG, 1, "and copy the stock update.bin to the drive.");
  for (;;) delay_ms(100);
}

#ifdef DT_FV2_REVC
// The processor hit a fault (startup.c comes here on a fresh stack): show where, to be photographed
__attribute__((noreturn)) void fault_show(const uint32_t *frame) {
  char b[32] = "at ", *p = b + 3;
  if ((uint32_t)frame >= 0x20000000u && (uint32_t)frame <= 0x2000FFE0u) p = fmt_hex(p, frame[6], 8);
  memcpy(p, "  cause ", 8);
  fmt_hex(p + 8, REG(0xE000ED28), 8);
  stop("DipStick crashed", b);
  for (;;) {}
}
#endif

#ifdef DT_FV3
// The USB serial port (usb.c). The computer sends a line, the answer starts with that line and ends
// with "ch> ", as on the other NanoVNAs. One command at a time: wait for "ch> " before the next.
//   version           what this firmware is and what it found on the board
//   capture           the screen as it is: 800 rows of 480 pixels from the top, two bytes a pixel,
//                     high byte first (5 bits red, 6 green, 5 blue)
//   capture rle       the same picture as runs: two bytes of colour, then one byte, the run's length
//                     less one. Runs go on across row ends until all 384000 pixels are sent.
//   key l|m|r [long]  press the left, middle or right key (long: held 0.8 s)
//   touch x y         a finger down at that pixel of the picture, or moved there; release lifts it
//   sweep             start, stop and points of the sweep the screen is running
//   frequencies       its frequencies, one a line
//   data              its last readings, "real imaginary" a line (corrected if a calibration is on)
//   scan f0 f1 n      measure n points from f0 to f1 Hz now: "frequency real imaginary" a line.
//                     Changes nothing the screens use. Waits for the screen's own sweep to end.
//   cal               "applied start stop points" or "none"
//   lcdread y n       n words (up to 960) read from row y in one go, in hex: for working out how
//                     this panel packs a row, which a faster capture needs
#include "usb.h"
static void usb_puts(const char *s) { usb_send(s, strlen(s)); }
static void usb_hex(uint32_t v, int digits) { char b[12]; b[0] = ' '; fmt_hex(b + 1, v, digits); usb_puts(b); }
static char *usb_fmt_u64(char *b, uint64_t v) {
  char t[20]; int n = 0;
  do { t[n++] = (char)('0' + v % 10); v /= 10; } while (v);
  while (n) *b++ = t[--n];
  *b = 0;
  return b;
}
static char *usb_fmt_f(char *b, float v) {              // six decimals
  if (v > 2000) v = 2000;
  if (v < -2000) v = -2000;
  return fmt_fix(b, (int32_t)(v * 1000000.0f + (v < 0 ? -0.5f : 0.5f)), 6);
}
static int usb_line(freq_t f, int with_f, const float *d) {     // one line of a sweep
  char b[56], *p = b;
  if (with_f) p = usb_fmt_u64(p, f);
  if (d) {
    if (with_f) *p++ = ' ';
    p = usb_fmt_f(p, d[0]); *p++ = ' '; p = usb_fmt_f(p, d[1]);
  }
  *p++ = '\r'; *p++ = '\n';
  return usb_send(b, (uint32_t)(p - b));
}
// The rest of the line if it starts with this word
static const char *usb_arg(const char *cmd, const char *word) {
  size_t n = strlen(word);
  return !strncmp(cmd, word, n) && (!cmd[n] || cmd[n] == ' ') ? cmd + n : NULL;
}
static const char *usb_num(const char *p, uint64_t *v) {
  uint64_t x = 0;
  if (!p) return NULL;
  while (*p == ' ') p++;
  if (*p < '0' || *p > '9') return NULL;
  while (*p >= '0' && *p <= '9') x = x * 10 + (uint32_t)(*p++ - '0');
  *v = x;
  return p;
}
static void usb_capture(int rle) {
  uint8_t b[192];
  int n = 0, run = 0;
  uint16_t last = 0;
  for (int y = 0; y < LCD_H; y++)
    for (int x = 0; x < LCD_W; x++) {
      uint16_t v = lcd_read_px(x, y);
      if (rle) {
        if (run && v == last && run < 256) { run++; continue; }
        if (run) { b[n++] = (uint8_t)(last >> 8); b[n++] = (uint8_t)last; b[n++] = (uint8_t)(run - 1); }
        last = v; run = 1;
      } else { b[n++] = (uint8_t)(v >> 8); b[n++] = (uint8_t)v; }
      if (n == sizeof b) { if (!usb_send(b, sizeof b)) return; n = 0; }
    }
  if (run) { b[n++] = (uint8_t)(last >> 8); b[n++] = (uint8_t)last; b[n++] = (uint8_t)(run - 1); }
  usb_send(b, (uint32_t)n);
}
static void usb_scan(freq_t lo, freq_t hi, int n) {
  bool apply = (cal_status & CALSTAT_APPLY) != 0;
  for (int i = 0; i < n; i++) {
    freq_t f = n > 1 ? lo + (freq_t)((uint64_t)(hi - lo) * (uint32_t)i / (uint32_t)(n - 1)) : lo;
    cf_t g;
    rf_set_freq(f);
    rf_measure_s11(&g, sweep_nsamp);
    float d[2] = {g.re, g.im};
    if (apply) { float c[3][2]; cal_interpolate(f, c); apply_error_term(d, c); }
    if (!usb_line(f, 1, d)) return;                 // nobody is reading
  }
}
static void usb_task(int top) {
  static uint8_t busy, have;
  static uint32_t since;
  static char cmd[40];
  const char *a;
  uint64_t v[3];
  if (busy) return;
  if (!have) {
    if (!usb_command(cmd, sizeof cmd)) return;
    have = 1; since = now_ms();
  }
  // Some commands wait for their moment (but never longer than 3 s): a measurement for the main
  // loop, a key for the one before it to have been let go and seen to be, a touch for the last
  // release to have been seen.
  if (now_ms() - since < 3000u) {
    if (!top && usb_arg(cmd, "scan")) return;
    if (usb_arg(cmd, "key") && (usb_key || last_button)) return;
    if (usb_arg(cmd, "touch") && usb_touch == 2) return;
  }
  busy = 1; have = 0;
  usb_puts(cmd); usb_puts("\r\n");
  if ((a = usb_arg(cmd, "capture"))) usb_capture(*a != 0);
  else if (usb_arg(cmd, "version")) {
    static const uint8_t reg[3] = {0x04, 0x30, 0x54};   // the three registers that decide where USB's 48 MHz comes from
    usb_puts("DipStick " DT_FV2_NAME DT_FV2_VERSION "\r\nSynthesizers: ");
    usb_puts(rf_v3_lmx() ? "LMX type" : "MAX type");
    usb_puts("\r\nScreen ID:");
    for (int i = 0; i < 3; i++) usb_hex(lcd_id[i], 2);
    usb_puts("\r\nClock:");
    for (int i = 0; i < 3; i++) usb_hex(REG(0x40021000u + reg[i]), 8);
    usb_puts("\r\n");
  } else if ((a = usb_arg(cmd, "key"))) {
    while (*a == ' ') a++;
    int k = *a == 'l' ? BUTTON_DOWN : *a == 'm' ? BUTTON_PUSH : *a == 'r' ? BUTTON_UP : 0;
    if (k) {
      usb_key_hold = strchr(a, ' ') ? 800 : 60;     // a second word: a long press
      usb_key_seen = 0;
      usb_key_until = now_ms() + 3000u;
      usb_key = (uint8_t)k;
    } else usb_puts("key l|m|r [long]\r\n");
  } else if ((a = usb_arg(cmd, "touch"))) {
    if (usb_num(usb_num(a, &v[0]), &v[1]) && v[0] < LCD_W && v[1] < LCD_H) {
      usb_touch_x = (int)v[0]; usb_touch_y = (int)v[1];
      usb_touch_until = now_ms() + 5000u;
      usb_touch = 1;
    } else usb_puts("touch x y\r\n");
  } else if (usb_arg(cmd, "release")) {
    if (usb_touch) { usb_touch = 2; usb_touch_until = now_ms() + 3000u; }
  } else if (usb_arg(cmd, "sweep")) {
    char b[56], *p = usb_fmt_u64(b, frequency0);
    *p++ = ' '; p = usb_fmt_u64(p, frequency1);
    *p++ = ' '; p = fmt_int(p, sweep_points);
    usb_puts(b); usb_puts("\r\n");
  } else if (usb_arg(cmd, "frequencies")) {
    for (int i = 0; i < sweep_points && usb_line(getFrequency(i), 1, NULL); i++) {}
  } else if (usb_arg(cmd, "data")) {
    for (int i = 0; i < sweep_points && usb_line(0, 0, measured[0][i]); i++) {}
  } else if ((a = usb_arg(cmd, "scan"))) {
    if (usb_num(usb_num(usb_num(a, &v[0]), &v[1]), &v[2]) && v[0] >= FREQUENCY_MIN && v[1] <= FREQUENCY_MAX
        && v[0] <= v[1] && v[2] >= 1 && v[2] <= 1001) usb_scan((freq_t)v[0], (freq_t)v[1], (int)v[2]);
    else usb_puts("scan start stop points: 50000 to 6300000000 Hz, 1 to 1001 points\r\n");
  } else if (usb_arg(cmd, "cal")) {
    if (cal_status & CALSTAT_APPLY) {
      char b[64], *p = b;
      p = usb_fmt_u64(p, cal_frequency0); *p++ = ' ';
      p = usb_fmt_u64(p, cal_frequency1); *p++ = ' ';
      fmt_int(p, cal_sweep_points);
      usb_puts("applied "); usb_puts(b); usb_puts("\r\n");
    } else usb_puts("none\r\n");
  } else if ((a = usb_arg(cmd, "lcdread"))) {
    if (usb_num(usb_num(a, &v[0]), &v[1]) && v[0] < LCD_H && v[1] >= 1 && v[1] <= 960) {
      lcd_read_start((int)v[0]);
      for (int i = 0; i < (int)v[1]; i++) {
        usb_hex(lcd_read_word(), 4);
        if ((i & 15) == 15) usb_puts("\r\n");
      }
      usb_puts("\r\n");
    } else usb_puts("lcdread row words\r\n");
  } else usb_puts("Commands: version, capture [rle], key l|m|r [long], touch x y, release, sweep,\r\n"
                  "frequencies, data, scan start stop points, cal, lcdread row words\r\n");
  usb_puts("ch> ");
  busy = 0;
}
static void fv3_usb_line(int y) {           // how far the computer got with the serial port
  static uint8_t shown = 0xFE;
  uint8_t s = usb_progress();
  if (s == shown) return;
  shown = s;
  fill(0, y, LCD_W, 30, C_BG);
  text(30, y, &dt_font_body, s == 0xFF ? C_BAD : s & 8 ? C_GOOD : C_MUTED, C_BG, 0,
       s == 0xFF ? "USB: off (no crystal clock)" : s & 8 ? "USB: serial port ready" : s & 4 ? "USB: computer found, address set" :
       s & 2 ? "USB: computer asking" : s & 1 ? "USB: computer seen" : "USB: no computer seen");
}

// Left key held at power-on: what this firmware finds on the board, with nothing to calibrate first.
// It stays up until the middle key is pressed, and shows which keys it sees held. This is the
// screen to photograph when something does not work. (The right key at power-on is taken: it
// picks the second register set for screens that answer 00 80 00.)
#define FV3_CHECK_HZ {100000u, 10000000u, 145000000u, 1000000000u, 2450000000u, 5800000000ull}
static int fv3_keys(void) {                 // the unit's own keys, or one sent by the computer
  int b = get_buttons();
  if ((b & usb_key) && !usb_key_seen) { usb_key_seen = 1; usb_key_until = now_ms() + usb_key_hold; }
  return (b & BUTTON_DOWN ? BTN_LEFT : 0) | (b & BUTTON_PUSH ? BTN_MID : 0) | (b & BUTTON_UP ? BTN_RIGHT : 0);
}
static int fv3_check_keys(int y) {
  static const char *const name[3] = {"left PC9", "middle PC8", "right PC7"};
  static const int16_t at[3] = {140, 240, 365};
  int k = fv3_keys();
  for (int i = 0; i < 3; i++) text(at[i], y, &dt_font_body, k & (1 << i) ? C_GOOD : C_MUTED, C_BG, 0, name[i]);
  fv3_usb_line(y + 34);
  usb_task(0);
  return k;
}
static void fv3_board_check(int rf) {
  static const freq_t at[] = FV3_CHECK_HZ;
  enum { ROWS = sizeof at / sizeof at[0] };
  char b[64], *p;
  int y = 150;
  fill(0, 0, LCD_W, LCD_H, C_BG);
  text(LCD_W / 2, 90, &dt_font_big, C_ACCENT, C_BG, 1, "NanoVNA-F V3 board check");
#define LINE(col, str) do { text(30, y, &dt_font_body, col, C_BG, 0, str); y += 34; } while (0)
  LINE(C_TEXT, rf_v3_lmx() ? "Synthesizers: LMX type (PC12 high)" : "Synthesizers: MAX type (PC12 low)");
  p = b; p += strlen(strcpy(p, "Screen ID: "));
  for (int i = 0; i < 3; i++) { p = fmt_hex(p, lcd_id[i], 2); *p++ = ' '; }
  strcpy(p, lcd_alt ? " (right key held)" : "");
  LINE(C_TEXT, b);
  LINE(rf & RF_SI5351_FOUND ? C_GOOD : C_BAD, rf & RF_SI5351_FOUND ? "Si5351 A (low-band source): answers" : "Si5351 A (low-band source): NO ANSWER");
  LINE(rf & RF_LO2_FOUND ? C_GOOD : C_BAD, rf & RF_LO2_FOUND ? "Si5351 B (second mixer): answers" : "Si5351 B (second mixer): NO ANSWER");
  LINE(rf & RF_ADC_RUNNING ? C_GOOD : C_BAD, rf & RF_ADC_RUNNING ? "Receiver sampling: running" : "Receiver sampling: NOT RUNNING");
  y += 10;
  LINE(C_MUTED, "Signal level, dB below full scale (g = gain step):");
  static const int16_t col[3] = {260, 360, 460};
  static const char *const head[3] = {"reference", "port 1", "port 2"};
  for (int k = 0; k < 3; k++) text(col[k], y, &dt_font_body, C_MUTED, C_BG, 2, head[k]);
  y += 34;
  const int ky = y + 34 * ROWS + 20;
  text(30, ky, &dt_font_body, C_MUTED, C_BG, 0, "Keys held:");
  text(LCD_W / 2, 750, &dt_font_body, C_MUTED, C_BG, 1, "Press the middle key to carry on.");
  int seen_up = 0, go = 0;                  // the middle key counts only after all keys were let go once
  while (!go) {
    for (int i = 0; i < ROWS && (rf & RF_ADC_RUNNING) && !go; i++) {
      rf_meas_t m;
      cf_t p2;
      int yy = y + 34 * i;
      rf_set_freq(at[i]);
      rf_measure(&m, 1500);
      rf_v3_port2(&p2, 1500);
      const cf_t *z[3] = {&m.ref, &m.dut, &p2};
      fill(0, yy, LCD_W, 30, C_BG);
      // number, unit and gain step each in a column of their own
      const int khz = at[i] < 1000000u;
      const uint16_t c = m.ok ? C_TEXT : C_BAD;
      *fmt_int(b, (int32_t)(at[i] / (khz ? 1000u : 1000000u))) = 0;
      text(79, yy, &dt_font_body, c, C_BG, 2, b);
      text(85, yy, &dt_font_body, c, C_BG, 0, khz ? "kHz" : "MHz");
      b[0] = 'g'; *fmt_int(b + 1, rf_v3_gain()) = 0;
      text(137, yy, &dt_font_body, c, C_BG, 0, b);
      for (int k = 0; k < 3; k++) {
        fmt_fix(b, (int32_t)(rf_level_db(z[k], 1500) * 10.0f), 1);
        text(col[k], yy, &dt_font_body, c, C_BG, 2, b);
      }
      int k = fv3_check_keys(ky);
      if (!k) seen_up = 1;
      if (seen_up && (k & BTN_MID)) go = 1;
    }
    for (int n = 0; n < 10 && !go; n++) {
      int k = fv3_check_keys(ky);
      if (!k) seen_up = 1;
      if (seen_up && (k & BTN_MID)) go = 1;
      delay_ms(20);
    }
  }
  while (fv3_keys() & BTN_MID) delay_ms(10);
  delay_ms(50);
  fill(0, 0, LCD_W, LCD_H, C_BG);
#undef LINE
}
#endif

int main(void) {
  __asm volatile ("cpsid i");
  for (int n = 0; n < 3; n++) { NVIC_ICER(n) = 0xFFFFFFFF; NVIC_ICPR(n) = 0xFFFFFFFF; }
  SYST_CSR = 0;
  SCB_VTOR = 0x08010000;
  int xtal = hw_clock_init();
  hw_gpio_init();
  lcd_init();
  dt_fv2_set_lcd(lcd_id);
  time_init();
  bat_init();
  touch_init();
#ifdef DT_FV3
  int keys0 = buttons();                    // the left key held at power-on asks for the board check
  usb_init();                               // the one interrupt in use: nothing else is enabled or left waiting
  REG(0xE000ED04) = (1u << 25) | (1u << 27);
  __asm volatile ("cpsie i");
#endif
  fill(0, 0, LCD_W, LCD_H, C_BG);
  if (!xtal) stop("Clock crystal not running", "DipStick cannot measure without it.");
  text(LCD_W / 2, 380, &dt_font_big, C_ACCENT, C_BG, 1, "DipStick");
  int rf = rf_init();
  if (!(rf & RF_ADC_RUNNING)) stop("Receiver sampling did not start", "Please report this.");
#ifdef DT_FV3                               // never run on a real unit: say what was found, for reports
  text(LCD_W / 2, 440, &dt_font_body, C_MUTED, C_BG, 1, "Experimental build for the NanoVNA-F V3");
  text(LCD_W / 2, 466, &dt_font_body, C_TEXT, C_BG, 1, rf_v3_lmx() ? "Synthesizers: LMX type" : "Synthesizers: MAX type");
  if (!(rf & RF_SI5351_FOUND)) text(LCD_W / 2, 492, &dt_font_body, C_BAD, C_BG, 1, "Signal source does not answer");
  if ((keys0 | buttons()) & BTN_LEFT) fv3_board_check(rf);
  else delay_ms(3000);
#endif
#ifdef DT_F1                                // never run on a real unit: say so, for reports
  text(LCD_W / 2, 440, &dt_font_body, C_MUTED, C_BG, 1, "Experimental build for the original NanoVNA-F");
  { // signal levels at 10 MHz, for reports: both should be well above the noise with nothing connected
    rf_meas_t m; char b[48], *p = b;
    rf_set_freq(10000000u);
    rf_measure(&m, 480);
    memcpy(p, "Signal check: ref ", 18); p += 18;
    p = fmt_int(p, (int32_t)rf_level_db(&m.ref, 480));
    memcpy(p, " dB, port ", 10); p += 10;
    p = fmt_int(p, (int32_t)rf_level_db(&m.dut, 480));
    memcpy(p, " dB", 4);
    text(LCD_W / 2, 466, &dt_font_body, m.ok ? C_TEXT : C_BAD, C_BG, 1, m.ok ? b : "Signal check: no samples");
  }
  delay_ms(4000);
#endif
#ifdef DT_FV2_REVC
  if (!(rf & RF_SI5351_FOUND)) {            // carry on: the screens can still be tried
    text(LCD_W / 2, 440, &dt_font_body, C_BAD, C_BG, 1, "Signal source does not answer");
    delay_ms(3000);
  }
#endif

  config_load();
  if (load_properties(0)) {                 // like NanoVNA-D: start on the first saved calibration, if there is one
    set_sweep_points(101);
    frequency0 = 13825000; frequency1 = 14525000;
  }
  if (!config.touch_ok) ui_touch_cal_exec();

#if !defined(DT_FV3) && !defined(DT_F1)     // how the V3's and the original F's drive chips are wired has not been checked
  callsign_read(drive_sector, (uint8_t *)spi_buffer);
#endif
  dt_ui_start();
  redraw_request = REDRAW_ALL;
  for (;;) {
    bool completed = sweep(true);
    input_poll();
    dt_ui_input();
    operation_requested = OP_NONE;
    if (completed) redraw_request |= REDRAW_PLOT;
    redraw_request |= REDRAW_BATTERY;
    if (dt_ui_draw(redraw_request)) redraw_request = 0;
#ifdef DT_FV3
    usb_task(1);
#endif
  }
}
