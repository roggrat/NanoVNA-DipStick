/*
 * DipStick for NanoVNA-F V2: signal source, receiver switching and sampling.
 * Written from scratch for this board. GPL v3 or later, like DipStick.
 */
#pragma once
#include <stdint.h>

typedef struct { float re, im; } cf_t;
typedef struct {
  cf_t ref, dut, aux;      /* receiver reading on the reference path, the test port, the internal standard */
  int lo, hi;              /* smallest and largest raw sample seen on the reference reading */
  int ok;                  /* 0 if the sampler did not deliver data */
} rf_meas_t;

#define RF_SI5351_FOUND 1
#define RF_ADC_RUNNING  2
int  rf_init(void);                       /* returns RF_* flags */
#ifdef DT_FV3
void rf_set_freq(uint64_t hz);            /* F V3: 50 kHz .. 6.3 GHz, past what 32 bits hold; waits for the source to settle */
#else
void rf_set_freq(uint32_t hz);            /* 50 kHz .. 3 GHz; waits for the source to settle */
#endif
void rf_measure(rf_meas_t *m, uint32_t nsamp);   /* nsamp is a multiple of 10 (1500 = 1 ms; Rev.C 750) */
int  rf_measure_s11(cf_t *g, uint32_t nsamp);    /* raw reflection (test port / reference); 0 if no data */
float rf_level_db(const cf_t *z, uint32_t nsamp);   /* signal level, dB below full scale */
#ifdef DT_FV3
int  rf_v3_lmx(void);                     /* 1: LMX2572-type synthesizers, 0: MAX2870-type (known after rf_init) */
#define RF_LO2_FOUND    4                 /* the second Si5351 (the fixed second mixer signal) answered */
int  rf_v3_gain(void);                    /* the receiver gain step in use, 0 (lowest) to 3 */
void rf_v3_port2(cf_t *z, uint32_t nsamp);   /* what comes in at port 2, at that gain (board check only) */
#endif
