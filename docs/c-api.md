# C, C++ and Swift

[include/dspr.h](https://github.com/fxd0h/dspr/blob/main/include/dspr.h) holds the whole interface with its rules. The names are those of the Rust
documentation, and so are the results, to the bit.

## Build

```bash
cargo rustc --release --lib --features c-api --crate-type staticlib
cc -Iinclude examples/c_example.c target/release/libdspr.a -lm -o target/c_example
```

With `--crate-type cdylib` it becomes a shared library. On Linux an old C library may also want `-lpthread -ldl`.

## Use

```c
#include "dspr.h"

/* Four voices, each sample 0 first, then each sample 1, ... */
dspr_effect* filter = dspr_biquad_new(4, dspr_low_pass(48000, 1000, DSPR_FLAT));
dspr_biquad_set(filter, 2, dspr_peak(48000, 300, 1.0, -6.0));   /* another setting for the third voice */
dspr_process(filter, frames, frame_count);                       /* in the audio thread, any count */
dspr_free(filter);
```

- Every effect has a `_new` function and one for new settings. `dspr_process`, `dspr_process_planar`, `dspr_reset` and `dspr_free` work for all.
- `_new` gives `NULL` if the number of voices is not 1, 2, 4, 8 or 16. A setting gives `false` for a voice that is not there, or if it belongs
  to another kind of effect.
- `dspr_reset_voice` makes one voice as new and leaves the others; `dspr_mixer_`, `dspr_matrix_`, `dspr_resampler_`, `dspr_head_` and `dspr_ears_reset_voice`
  do the same for those objects. Fade a loud voice out first.
- Only `_new` and `_free` touch the memory allocator. Do not call them in the audio thread.
- One effect belongs to one thread at a time.

## Resampler, matrix, room and headphones

These have types and `_free` functions of their own: `dspr_resampler`, `dspr_matrix`, `dspr_head`, `dspr_ears`, `dspr_ear_filters`, and the all-pass
and the reverb. `dspr_from_i16` and its kind turn whole numbers into floats and back, `dspr_distance_gain`, `dspr_doppler` and `dspr_direction` place a
sound. More than 16 voices around one listener go through one bank of filters: each `dspr_ears` adds to the buses with `dspr_ears_add_to_buses`, and
`dspr_ear_filters_add` turns the buses into stereo. [examples/c_example.c](https://github.com/fxd0h/dspr/blob/main/examples/c_example.c) does it.

## Swift

`include/module.modulemap` lets Swift import the header as `CDspr`.
[examples/example.swift](https://github.com/fxd0h/dspr/blob/main/examples/example.swift) wraps an effect in a class and gives it two buffers, as an audio
unit gets them:

```bash
swiftc -I include -L target/release examples/example.swift -o target/swift_example
```

<!-- SPDX-License-Identifier: GPL-3.0-only
     Copyright (C) 2026 fxd0h <weimaraner@gmail.com> -->
