/* SPDX-License-Identifier: GPL-3.0-only
 * Copyright (C) 2026 fxd0h <weimaraner@gmail.com>
 *
 * Four voices through one filter, a limiter and a mixer, and a check that the plain form gives the same bits. Builds as C and as C++.
 *
 *     cargo rustc --release --features c-api --crate-type staticlib
 *     cc -Iinclude examples/c_example.c target/release/libdspr.a -lm -o target/c_example
 */
#include "dspr.h"

#include <stdio.h>
#include <string.h>

enum { VOICES = 4, FRAMES = 480 };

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
    return 0;
}
