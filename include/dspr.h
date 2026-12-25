/* SPDX-License-Identifier: GPL-3.0-only
 * Copyright (C) 2026 fxd0h <weimaraner@gmail.com>
 *
 * dspr: sound functions for 1, 2, 4, 8 or 16 voices at once that give the same bits on every machine.
 * The Rust documentation (https://docs.rs/dspr) says what each effect does; the names are the same.
 *
 * Build the library:
 *     cargo rustc --release --features c-api --crate-type staticlib      (or cdylib)
 *
 * Voices. "voices" must be 1, 2, 4, 8 or 16, else a _new function gives NULL. "voice" counts from 0; a function that takes one gives
 * false if there is no such voice or the effect is of another kind.
 *
 * Frames. A block of "count" frames holds count * voices samples: sample 0 of every voice, then sample 1 of every voice, and so on.
 *
 * Threads. The _new and _free functions allocate and release memory; all others do not, and neither lock nor wait. An effect may move
 * from one thread to another, but only one may use it at a time.
 */
#ifndef DSPR_H
#define DSPR_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct dspr_effect dspr_effect;
typedef struct dspr_mixer dspr_mixer;
typedef struct dspr_curve dspr_curve;

/* y[n] = b0 x[n] + b1 x[n-1] + b2 x[n-2] - a1 y[n-1] - a2 y[n-2] */
typedef struct { float b0, b1, b2, a1, a2; } dspr_biquad_settings;
/* y[n] = a x[n] - b y[n-1] */
typedef struct { float a, b; } dspr_one_pole_settings;
typedef struct { float g, k, mix[3]; } dspr_svf_settings;
/* threshold, knee and makeup in decibels; attack and release in seconds; ratio 1 or more */
typedef struct { double threshold, ratio, knee, attack, release, makeup; } dspr_compressor_settings;

/* q of a low-pass or high-pass filter without a peak */
#define DSPR_FLAT 0.70710678118654752

/* Settings from a rate and a frequency, both per second, a width and a gain in decibels. */
dspr_biquad_settings dspr_low_pass(double rate, double freq, double q);
dspr_biquad_settings dspr_high_pass(double rate, double freq, double q);
dspr_biquad_settings dspr_band_pass(double rate, double freq, double q);
dspr_biquad_settings dspr_notch(double rate, double freq, double q);
dspr_biquad_settings dspr_all_pass(double rate, double freq, double q);
dspr_biquad_settings dspr_peak(double rate, double freq, double q, double gain);
dspr_biquad_settings dspr_low_shelf(double rate, double freq, double q, double gain);
dspr_biquad_settings dspr_high_shelf(double rate, double freq, double q, double gain);
double dspr_response(dspr_biquad_settings settings, double rate, double freq);
dspr_one_pole_settings dspr_one_pole_low_pass(double rate, double freq);
dspr_svf_settings dspr_svf_low_pass(double rate, double freq, double q);
dspr_svf_settings dspr_svf_high_pass(double rate, double freq, double q);
dspr_svf_settings dspr_svf_band_pass(double rate, double freq, double q);
dspr_svf_settings dspr_svf_notch(double rate, double freq, double q);
dspr_svf_settings dspr_svf_peak(double rate, double freq, double q, double gain);
dspr_svf_settings dspr_svf_low_shelf(double rate, double freq, double q, double gain);
dspr_svf_settings dspr_svf_high_shelf(double rate, double freq, double q, double gain);

/* Effects. All voices begin with the same settings. "samples" is the length of a move; 0 is at once. Delays are in samples, "longest" at most 10 million. */
dspr_effect* dspr_biquad_new(size_t voices, dspr_biquad_settings settings);
bool dspr_biquad_set(dspr_effect* effect, size_t voice, dspr_biquad_settings settings);
dspr_effect* dspr_one_pole_new(size_t voices, dspr_one_pole_settings settings);
bool dspr_one_pole_set(dspr_effect* effect, size_t voice, dspr_one_pole_settings settings);
dspr_effect* dspr_svf_new(size_t voices, dspr_svf_settings settings);
bool dspr_svf_move_to(dspr_effect* effect, size_t voice, dspr_svf_settings settings, uint32_t samples);
dspr_effect* dspr_envelope_new(size_t voices, double rate, double attack, double release);
bool dspr_envelope_set(dspr_effect* effect, size_t voice, double rate, double attack, double release);
dspr_effect* dspr_comb_new(size_t voices, size_t longest, float delay, float feedback);
bool dspr_comb_set(dspr_effect* effect, size_t voice, float delay, float feedback);
dspr_effect* dspr_delay_new(size_t voices, size_t longest, float delay);
bool dspr_delay_move_to(dspr_effect* effect, size_t voice, float delay, uint32_t samples);
dspr_effect* dspr_gain_new(size_t voices, float gain);
bool dspr_gain_move_to(dspr_effect* effect, size_t voice, float gain, uint32_t samples);
dspr_effect* dspr_compressor_new(size_t voices, double rate, dspr_compressor_settings settings);
bool dspr_compressor_set(dspr_effect* effect, size_t voice, double rate, dspr_compressor_settings settings);
dspr_effect* dspr_limiter_new(size_t voices, double rate, double ceiling, double ahead, double release);
bool dspr_limiter_set(dspr_effect* effect, size_t voice, double rate, double ceiling, double release);
/* Compressor and limiter: turn all voices down together. */
bool dspr_link(dspr_effect* effect, bool linked);

/* For every effect. */
void dspr_process(dspr_effect* effect, float* frames, size_t count);
/* The same bits, slowly, from the formulas line by line. */
void dspr_process_plain(dspr_effect* effect, float* frames, size_t count);
/* One buffer of "count" samples for each voice; no two may have a common part. */
void dspr_process_planar(dspr_effect* effect, float* const* voices, size_t count);
void dspr_reset(dspr_effect* effect);
size_t dspr_voices(const dspr_effect* effect);
/* How many samples the output is late: 0 for all but the limiter. */
size_t dspr_latency(const dspr_effect* effect);
void dspr_free(dspr_effect* effect);

/* A curve through "count" points {x, y} with count - 1 control points between them, or straight lines if "controls" is NULL. */
dspr_curve* dspr_curve_new(const float (*points)[2], size_t count, const float (*controls)[2]);
/* Changes each x into the value there. */
void dspr_curve_read(const dspr_curve* curve, float* block, size_t count);
void dspr_curve_free(dspr_curve* curve);

/* Adds voices to a stereo sum of "count" frames. */
void dspr_pan(double place, float (*gains)[2]);
dspr_mixer* dspr_mixer_new(size_t voices, float left, float right);
bool dspr_mixer_move_to(dspr_mixer* mixer, size_t voice, float left, float right, uint32_t samples);
void dspr_mixer_add(dspr_mixer* mixer, const float* frames, float* stereo, size_t count);
void dspr_mixer_free(dspr_mixer* mixer);

#ifdef __cplusplus
}
#endif

#endif
