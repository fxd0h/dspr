# How dspr works

## A block goes through

![A block of frames goes through the fast or the plain form; settings and memory belong to each voice, and both forms leave the same bits](https://raw.githubusercontent.com/fxd0h/dspr/main/docs/assets/block.svg)

An effect holds two things for each voice: its settings, and its memory (for a biquad the last two inputs and outputs). A call to
`process` loads both into registers, goes through the block, and writes the memory back. Nothing else is kept, so the next call
goes on exactly where this one stopped, and it does not matter where a signal was cut.

There are two ways through the block. `process_plain` does one voice after another, with single numbers, as the formula in the documentation of
each effect says it. `process` does all voices at the same time with vector instructions:

| processor | what `process` uses |
|---|---|
| ARM64 | NEON, always there |
| x86-64 with AVX2 and FMA | the same loops, compiled for these instructions; asked for while the program runs |
| all others | the plain form |

## Voices at once

![One filter alone waits for its own last output most of the time; eight voices in two vectors take the same steps](https://raw.githubusercontent.com/fxd0h/dspr/main/docs/assets/voices.svg)

A filter cannot do four samples of one sound at once, because each output needs the one before it. The processor could start many more
steps, but it has to wait. Other voices do not depend on this output, so they fill the wait: a vector holds one sample of each of four
voices, and two or four vectors go side by side.

The comb is different. Its output needs a sample that is one delay old, so with a delay of 4 or more it does four samples of one voice at once,
and each voice may have a delay of its own.

## Why the bits are the same

IEEE 754 says exactly what an addition, a multiplication, a division and a square root give, to the last bit. It says the same for the fused
multiply-add, which computes `p q + r` with one rounding. Three things usually break that, and here is what dspr does about them:

- *The order of the steps.* `(a + b) + c` and `a + (b + c)` differ. Every formula here has a fixed order, and Rust does not change it.
- *Fused or not.* A compiler for C may join a multiplication and an addition where the processor can. Here each fused step is
  written as one. A processor without the instruction gets the same result from steps with `f64`.
- *Functions of the system.* Sine and power functions differ from one system to another. The filter design has its own.

`tests/every_machine.rs` holds hashes of the results. They were written down on ARM64, and x86-64 gives the same.

What stays open: the bits of a result that is not a number, and threads that are not in the default floating-point mode.

## How it is tested

- Fast against plain for 1, 2, 4, 8 and 16 voices, with sound, very large and very small numbers, infinities, NaN and any 32 bits as
  input, memory and settings; in blocks of 0 to 4,096 frames, whole and cut at random.
- Each voice beside others against the same voice alone, and frames against one buffer for each voice.
- The levels of all filter designs against the analogue filters that they stand for.
- A counter in place of the memory allocator, which must not move while sound is processed.
- `tools/faults.py` puts one fault after another into a copy of the library and expects the tests to fail each time.

<!-- SPDX-License-Identifier: GPL-3.0-only
     Copyright (C) 2026 fxd0h <weimaraner@gmail.com> -->
