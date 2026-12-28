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

/* A room: seconds until low tones have fallen by 60 dB, the same for the frequency "high" in Hz, diffusion from 0 to 1, and which of two ways to listen. */
typedef struct {
    double time, high_time, high, diffusion;
    bool other_side;
} dspr_reverb_settings;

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
dspr_effect* dspr_all_pass_new(size_t voices, size_t longest, size_t delay, float gain);
bool dspr_all_pass_set(dspr_effect* effect, size_t voice, size_t delay, float gain);
dspr_effect* dspr_reverb_new(size_t voices, double rate, double size, double before, dspr_reverb_settings settings);
bool dspr_reverb_move_to(dspr_effect* effect, size_t voice, dspr_reverb_settings settings, uint32_t samples);
/* Compressor and limiter: turn all voices down together. */
bool dspr_link(dspr_effect* effect, bool linked);

/* For every effect. */
void dspr_process(dspr_effect* effect, float* frames, size_t count);
/* The same bits, slowly, from the formulas line by line. */
void dspr_process_plain(dspr_effect* effect, float* frames, size_t count);
/* One buffer of "count" samples for each voice; no two may have a common part. */
void dspr_process_planar(dspr_effect* effect, float* const* voices, size_t count);
void dspr_reset(dspr_effect* effect);
/* Makes one voice as new and leaves the others as they are, bit for bit: for a voice that gets another sound. Its settings stay, and a move of them ends at
   its target. No memory is asked for. If the voice was loud this is heard as a click: fade it out first. False for a voice that is not there, and for NULL.
   The other objects have the same function under their own names. */
bool dspr_reset_voice(dspr_effect* effect, size_t voice);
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
bool dspr_mixer_reset_voice(dspr_mixer* mixer, size_t voice);
void dspr_mixer_free(dspr_mixer* mixer);

/* Adds voices to 1, 2, 4, 6 or 8 outputs, with one gain for each voice in each output. "gains" holds one number for each output. */
typedef struct dspr_matrix dspr_matrix;
dspr_matrix* dspr_matrix_new(size_t voices, size_t outputs, const float* gains);
bool dspr_matrix_move_to(dspr_matrix* matrix, size_t voice, const float* gains, uint32_t samples);
void dspr_matrix_add(dspr_matrix* matrix, const float* frames, float* sum, size_t count);
bool dspr_matrix_reset_voice(dspr_matrix* matrix, size_t voice);
void dspr_matrix_free(dspr_matrix* matrix);

/* Plays each voice at a speed of its own: samples of the sound for each sample of the output. The filter is made for "speed". */
enum { DSPR_LINEAR, DSPR_CUBIC, DSPR_QUICK, DSPR_GOOD, DSPR_FINE };
typedef struct {
    const float* samples;
    size_t length;
    size_t loop_start, loop_end; /* after sample loop_end - 1 comes loop_start; loop_end = 0: no loop */
} dspr_sound;
typedef struct dspr_resampler dspr_resampler;
dspr_resampler* dspr_resampler_new(size_t voices, uint32_t quality, double speed);
/* The filter follows the speed of each voice, up to "highest". And one more, with any number of voices, that has the tables of another. */
dspr_resampler* dspr_resampler_new_following(size_t voices, uint32_t quality, double speed, double highest);
dspr_resampler* dspr_resampler_sharing(const dspr_resampler* resampler, size_t voices, double speed);
bool dspr_resampler_move_to(dspr_resampler* resampler, size_t voice, double speed, uint32_t samples);
/* How many samples a voice will take for so many outputs, and how many it reads beyond the one that it plays. */
size_t dspr_resampler_needs(const dspr_resampler* resampler, size_t voice, size_t outputs);
size_t dspr_resampler_ahead(const dspr_resampler* resampler);
/* One sound and one place for each voice. "at" is the next sample to take, 0 at the beginning; it goes on by itself. */
void dspr_resampler_process(dspr_resampler* resampler, const dspr_sound* sounds, size_t* at, float* frames, size_t count);
void dspr_resampler_reset(dspr_resampler* resampler);
bool dspr_resampler_reset_voice(dspr_resampler* resampler, size_t voice);
void dspr_resampler_free(dspr_resampler* resampler);

/* Sounds in memory with halved copies, and what plays them: a fast voice takes hardly more time than a slow one. The samples are copied. */
typedef struct dspr_recording dspr_recording;
dspr_recording* dspr_recording_new(const dspr_sound* sound, double highest);
void dspr_recording_free(dspr_recording* recording);
/* Samples in the sound and its copies together, 4 bytes each; and which sample of the sound a place is, with its part. */
size_t dspr_recording_samples(const dspr_recording* recording);
double dspr_recording_sample_at(const dspr_recording* recording, uint64_t place);
typedef struct dspr_player dspr_player;
dspr_player* dspr_player_new(size_t voices, uint32_t quality, double speed);
dspr_player* dspr_player_sharing(const dspr_player* player, size_t voices, double speed);
bool dspr_player_move_to(dspr_player* player, size_t voice, double speed, uint32_t samples);
bool dspr_player_go_to(dspr_player* player, size_t voice, size_t sample);
/* Where a voice is, in 1 / 2^32 of a sample, and how fast it goes. With both another voice starts in step, to the last bit. */
uint64_t dspr_player_place(const dspr_player* player, size_t voice);
double dspr_player_speed(const dspr_player* player, size_t voice);
bool dspr_player_go_to_place(dspr_player* player, size_t voice, uint64_t place);
/* As new, at the start; for another place call dspr_player_go_to after it. */
bool dspr_player_reset_voice(dspr_player* player, size_t voice);
bool dspr_player_ended(const dspr_player* player, size_t voice, const dspr_recording* recording);
/* One recording for each voice; each goes on in it by itself. */
void dspr_player_process(dspr_player* player, const dspr_recording* const* recordings, float* frames, size_t count);
void dspr_player_free(dspr_player* player);

/* Whole numbers of 16 and 24 bits, the latter in three bytes or in the lower part of an int32_t. "from" and "to" must not have a common part. */
void dspr_from_i16(const int16_t* from, float* to, size_t count);
void dspr_to_i16(const float* from, int16_t* to, size_t count);
void dspr_from_i24(const uint8_t (*from)[3], float* to, size_t count);
void dspr_to_i24(const float* from, uint8_t (*to)[3], size_t count);
void dspr_from_i24_in_32(const int32_t* from, float* to, size_t count);
void dspr_to_i24_in_32(const float* from, int32_t* to, size_t count);

/* Gain over a distance, and the speed at which a moving sound must be played. Places and velocities have three numbers each. */
enum { DSPR_INVERSE, DSPR_LINE, DSPR_POWER };
double dspr_distance_gain(uint32_t fall, double nearest, double farthest, double rolloff, double distance);
double dspr_doppler(double sound, const double (*listener)[3], const double (*its_velocity)[3], const double (*source)[3], const double (*velocity)[3]);

/* Voices around a listener with headphones. "side" goes from -1, left, to 1, right. */
typedef struct dspr_head dspr_head;
dspr_head* dspr_head_new(size_t voices, double rate, double radius);
bool dspr_head_move_to(dspr_head* head, size_t voice, double side, float gain, uint32_t samples);
void dspr_head_add(dspr_head* head, const float* frames, float* stereo, size_t count);
void dspr_head_reset(dspr_head* head);
bool dspr_head_reset_voice(dspr_head* head, size_t voice);
void dspr_head_free(dspr_head* head);

/* The same with height, front and back, from a measured head. "toward" says how far to the right, up and to the front the sound is; dspr_direction works it
   out from the listener's place, where the head looks, and the top of the head, in a world with x to the right, y to the front and z up. */
enum { DSPR_KU100, DSPR_KEMAR };
typedef struct dspr_ears dspr_ears;
void dspr_direction(const double (*listener)[3], const double (*front)[3], const double (*up)[3], const double (*source)[3], double (*toward)[3]);
dspr_ears* dspr_ears_new(size_t voices, double rate, uint32_t model);
bool dspr_ears_move_to(dspr_ears* ears, size_t voice, const double (*toward)[3], float gain, uint32_t samples);
void dspr_ears_add(dspr_ears* ears, const float* frames, float* stereo, size_t count);
void dspr_ears_reset(dspr_ears* ears);
bool dspr_ears_reset_voice(dspr_ears* ears, size_t voice);
void dspr_ears_free(dspr_ears* ears);

/* More than 16 voices through one bank of filters: set the buses, 16 numbers for each frame, to 0, let each dspr_ears add to them, then add the filters' output to
   the stereo sum. Rate and model must be the same everywhere. */
typedef struct dspr_ear_filters dspr_ear_filters;
void dspr_ears_add_to_buses(dspr_ears* ears, const float* frames, float* buses, size_t count);
dspr_ear_filters* dspr_ear_filters_new(double rate, uint32_t model);
void dspr_ear_filters_add(dspr_ear_filters* filters, const float* buses, float* stereo, size_t count);
void dspr_ear_filters_reset(dspr_ear_filters* filters);
void dspr_ear_filters_free(dspr_ear_filters* filters);

#ifdef __cplusplus
}
#endif

#endif
