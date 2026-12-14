/*
 * DipStick for the NanoVNA-F V3: a USB serial port (see usb.c).
 * Written from scratch for this board. GPL v3 or later, like DipStick.
 */
#pragma once
#include <stdint.h>

void usb_init(void);                           /* needs the 168 MHz clock; does nothing without it */
void usb_isr(void);                            /* interrupt 20 */
/* A line the computer sent, without its line end. 0 = nothing waiting. */
int  usb_command(char *buf, int size);
/* Sends n bytes (n = 0: an empty packet). 0 = the computer is not reading. Not for the interrupt. */
int  usb_send(const void *data, uint32_t n);
/* How far the computer got: bit 0 bus reset seen, 1 first request, 2 address set, 3 port set up.
   0xFF = the port was not started. */
uint8_t usb_progress(void);
