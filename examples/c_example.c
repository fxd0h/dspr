/* SPDX-License-Identifier: GPL-3.0-only
 * Copyright (C) 2026 fxd0h <weimaraner@gmail.com>
 *
 * Four voices through one filter, a limiter and a mixer, and a check that the plain form gives the same bits. Then four sounds at other speeds, one of
 * them in a loop, around a listener with headphones, once directly and once through a shared bank of filters. Builds as C and as C++.
 *
 *     cargo rustc --release --features c-api --crate-type staticlib
 *     cc -Iinclude examples/c_example.c target/release/libdspr.a -lm -o target/c_example
 */
#include "dspr.h"

#include <stdio.h>
#include <string.h>

enum { VOICES = 4, FRAMES = 480 };

/* Four sounds through a resampler and `Ears`. With one bank of filters for many dspr_ears, more than 16 voices cost the filters only once. */
static int around(void) {
    static float sound[1000], voices[256 * VOICES], direct[256 * 2], shared[256 * 2], buses[256 * 16];
    const double toward[VOICES][3] = {{-1, 0, 0}, {1, 0, 0}, {0, 1, 1}, {0, 0, -1}}; /* right, up, front */
    dspr_sound sounds[VOICES];
    size_t at[VOICES] = {0}, i, voice;
    for (i = 0; i < 1000; i++) sound[i] = (float)(int)(i % 100) / 100.0f - 0.5f;
    for (voice = 0; voice < VOICES; voice++) {
        sounds[voice].samples = sound;
        sounds[voice].length = 1000;
        sounds[voice].loop_start = 0;
        sounds[voice].loop_end = voice == 0 ? 1000 : 0;
    }

    dspr_resampler* speeds = dspr_resampler_new(VOICES, DSPR_GOOD, 1.0);
    dspr_ears* one = dspr_ears_new(VOICES, 48000, DSPR_KU100);
    dspr_ears* other = dspr_ears_new(VOICES, 48000, DSPR_KU100);
    dspr_ear_filters* filters = dspr_ear_filters_new(48000, DSPR_KU100);
    dspr_resampler_move_to(speeds, 0, 1.3, 4800);
    for (voice = 0; voice < VOICES; voice++) {
        dspr_ears_move_to(one, voice, &toward[voice], 0.5f, 256);
        dspr_ears_move_to(other, voice, &toward[voice], 0.5f, 256);
    }
    dspr_resampler_process(speeds, sounds, at, voices, 256);
    dspr_ears_add(one, voices, direct, 256);
    dspr_ears_add_to_buses(other, voices, buses, 256);
    dspr_ear_filters_add(filters, buses, shared, 256);
    int differ = memcmp(direct, shared, sizeof direct) != 0;
    float loudest = 0;
    for (i = 0; i < 256 * 2; i++) if (direct[i] > loudest) loudest = direct[i];
    /* The second voice gets another sound: make that one voice new in each object. */
    if (!dspr_resampler_reset_voice(speeds, 1) || !dspr_ears_reset_voice(one, 1)) differ = 1;
    dspr_ear_filters_free(filters);
    dspr_ears_free(other);
    dspr_ears_free(one);
    dspr_resampler_free(speeds);
    if (differ || loudest <= 0) return puts("the two ways to the ears differ, or are silent"), 1;
    printf("around the listener: loudest sample %.3f\n", loudest);
    return 0;
}

int main(void) {
    static float block[FRAMES * VOICES], again[FRAMES * VOICES], stereo[FRAMES * 2];
    unsigned int noise = 1;
    size_t i, voice;
    for (i = 0; i < FRAMES * VOICES; i++) {
        noise = noise * 1664525u + 1013904223u;
        block[i] = (float)(int)(noise >> 1) / 1073741824.0f - 1.0f;
    }
    memcpy(again, block, sizeof block);

    dspr_effect* filter = dspr_biquad_new(VOICES, dspr_low_pass(48000, 500, DSPR_FLAT));
    for (voice = 1; voice < VOICES; voice++) dspr_biquad_set(filter, voice, dspr_low_pass(48000, 500.0 * (double)(voice + 1), DSPR_FLAT));
    dspr_process(filter, block, FRAMES);
    dspr_reset(filter);
    dspr_process_plain(filter, again, FRAMES);
    if (memcmp(block, again, sizeof block) != 0) return puts("the two forms differ"), 1;

    dspr_effect* limiter = dspr_limiter_new(VOICES, 48000, -12, 0.001, 0.1);
    dspr_process(limiter, block, FRAMES);
    dspr_mixer* mixer = dspr_mixer_new(VOICES, 0.5f, 0.5f);
    dspr_mixer_add(mixer, block, stereo, FRAMES);
    float loudest = 0;
    for (i = 0; i < FRAMES * 2; i++) if (stereo[i] > loudest) loudest = stereo[i];
    printf("%zu voices, limiter late by %zu samples, loudest sample of the mix %.3f\n", dspr_voices(filter), dspr_latency(limiter), loudest);

    if (dspr_biquad_new(3, dspr_low_pass(48000, 500, 1)) != NULL || dspr_gain_move_to(filter, 0, 1, 0)) return puts("a wrong call was taken"), 1;
    dspr_mixer_free(mixer);
    dspr_free(limiter);
    dspr_free(filter);
    return around();
}
