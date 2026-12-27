/* SPDX-License-Identifier: GPL-3.0-only
 * Copyright (C) 2026 fxd0h <weimaraner@gmail.com>
 *
 * An engine in a loop that gets faster, a second voice that joins it in step, and both around the head of a listener. Builds as C and as C++.
 *
 *     cargo rustc --release --features c-api --crate-type staticlib
 *     cc -Iinclude examples/c_player.c target/release/libdspr.a -lm -o target/c_player
 */
#include "dspr.h"

#include <stdio.h>

enum { VOICES = 2, BLOCK = 256, LENGTH = 4801 };

int main(void) {
    static float engine[LENGTH], voices[BLOCK * VOICES], stereo[BLOCK * 2];
    const double left[3] = {-1, 0, 0.5}, above[3] = {0, 1, 0.2}; /* right, up, front */
    size_t i, n;
    for (i = 0; i < LENGTH; i++) engine[i] = (float)(i * 40 % LENGTH) / LENGTH - 0.5f;

    /* Made outside of the audio thread. The recording holds a copy of the sound, so the sound may go. */
    dspr_sound sound;
    sound.samples = engine;
    sound.length = LENGTH;
    sound.loop_start = 0;
    sound.loop_end = LENGTH;
    dspr_recording* recording = dspr_recording_new(&sound, 4.7);
    dspr_player* player = dspr_player_new(VOICES, DSPR_GOOD, 1.0);
    dspr_ears* ears = dspr_ears_new(VOICES, 48000, DSPR_KU100);
    if (!recording || !player || !ears) return puts("a wrong number of voices, or a sound that is too long"), 1;
    printf("%d samples of sound, %zu with the copies\n", LENGTH, dspr_recording_samples(recording));

    /* From here on nothing allocates. The second voice is silent at first. */
    const dspr_recording* recordings[VOICES] = {recording, recording};
    dspr_player_move_to(player, 0, 4.7, 200 * BLOCK);
    dspr_ears_move_to(ears, 0, &left, 0.5f, 0);
    dspr_ears_move_to(ears, 1, &above, 0.0f, 0);
    for (n = 0; n < 400; n++) {
        if (n == 300) {
            dspr_player_move_to(player, 1, dspr_player_speed(player, 0), 0);
            dspr_player_go_to_place(player, 1, dspr_player_place(player, 0));
            dspr_ears_move_to(ears, 1, &above, 0.5f, BLOCK);
        }
        dspr_player_process(player, recordings, voices, BLOCK);
        for (i = 0; i < BLOCK * 2; i++) stereo[i] = 0;
        dspr_ears_add(ears, voices, stereo, BLOCK);
        for (i = 0; n >= 300 && i < BLOCK; i++) {
            if (voices[2 * i] != voices[2 * i + 1]) return puts("the two voices are not in step"), 1;
        }
    }
    printf("both voices at sample %.3f, in step\n", dspr_recording_sample_at(recording, dspr_player_place(player, 1)));
    float loudest = 0;
    for (i = 0; i < BLOCK * 2; i++) if (stereo[i] > loudest) loudest = stereo[i];

    dspr_ears_free(ears);
    dspr_player_free(player);
    dspr_recording_free(recording);
    return loudest > 0 ? 0 : 1;
}
