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

The comb and the delay are different. The comb's output needs a sample that is one delay old, so with a delay of 4 or more it does four
samples of one voice at once, and each voice may have a delay of its own. A delay that stands still does the same with any length.

## Four samples of one voice at once

The module `block` (ARM64 only) goes another way for one voice. In the formula of a filter the last output can be replaced by its own formula, and so on, until
four outputs depend only on four new inputs and on what was there before them:

```text
y[n]   = a x[n] - b y[n-1]
y[n+1] = a x[n+1] - a b x[n] + b b y[n-1]
```

The factors, such as `a b`, are computed once for each block. Then one vector step gives four samples, and the wait for the last output comes once in four
samples. The numbers are the same on paper, but they are rounded at other places, so the bits are not those of `OnePole` and `Biquad`.

Two filters in a row do not gain from this with their rounding rules. There the longest path from one sample to the next is five steps for two samples, and only more
voices fill the wait.

## Settings that move

`Svf`, `Gain`, `Delay` and `Mixer` move each setting in a straight line: every sample adds the same step, and the last one takes the target
itself, so no error is left. The state-variable filter moves the numbers `g` and `k` of its formula and computes the rest from them for every
sample. That keeps it stable at each point of the way, which a biquad with moving coefficients need not be.

## The limiter

It delays the sound by L - 1 samples. For each sample it knows how far it must go down, takes the smallest such gain of the last L samples, and then
the mean of the last L of those. The mean moves in a straight line toward a peak and arrives with it. Smallest and mean are each
kept as two halves, one for the block of L samples that is under way and one for the block before, so the work for a sample does not grow
with L, and rounding errors cannot pile up.

## Sounds that change their speed

A sound played faster than it was made holds tones that have no place in the output any more, and a filter must take them away before they fold back. `Resampler::new` has one table of
weights, made for the fastest speed. At slower ones it takes away too much. `Resampler::following` has 16 tables for each doubling of the speed and reads between the two around it. The faster the
voice, the longer the table: at the speed 4 it looks at four times as many samples.

`Player` avoids that with copies of the sound that hold a half, a quarter and an eighth of its samples. A voice at the speed 4.7 reads the second copy at 1.175. Shortly before the speed
reaches the next copy the two are blended, so nothing jumps there. A place is always counted in samples of the sound, and a loop goes around in those too. If the length of the loop is no
multiple of 8, the samples of a copy lie at other places of the loop after each time around, and the voice reads between them as it does everywhere.

## Voices around the listener

A measured head gives a response of a few hundred numbers for each direction and ear. To run it for each voice costs as many steps. `Ears` takes each response apart: a delay, and a
weighted sum of eight filters which are the same for all directions. The voices are then delayed, weighted and added up into eight sums for each ear, and only these go through the
filters. So the filters cost the same for one voice and for sixteen, and with `EarFilters` for any number.

While a sound moves, its delay lies at another place between two samples for every output, and each place has weights of its own. For a slow move they are made only for every eighth
output: the sound is read once with the weights before and once with those behind, and the result goes in a straight line from the one to the other. Against the moving tone itself this
is no worse than weights for every output: a test compares the two.

Eight filters were chosen because they bring the error (1.3 and 1.5 dB) down to the difference between the two ears of the same dummy (1.6 and 1.5 dB). Four would leave
2.1 dB, sixteen 0.5 dB before the grid of directions adds its part.

## Why the bits are the same

IEEE 754 says exactly what an addition, a multiplication, a division and a square root give, to the last bit. It says the same for the fused
multiply-add, which computes `p q + r` with one rounding. Three things usually break that, and here is what dspr does about them:

- *The order of the steps.* `(a + b) + c` and `a + (b + c)` differ. Every formula here has a fixed order, and Rust does not change it.
- *Fused or not.* A compiler for C may join a multiplication and an addition where the processor can. Here each fused step is
  written as one. A processor without the instruction gets the same result from steps with `f64`.
- *Functions of the system.* Sine and power functions differ from one system to another. The filter design has its own.

`tests/every_machine.rs` holds hashes of the results. They were written down on ARM64, and x86-64 gives the same.

What stays open: the bits of a result that is not a number, and, outside the module `block`, threads that are not in the default floating-point mode.

## How it is tested

- Fast against plain for 1, 2, 4, 8 and 16 voices, with sound, very large and very small numbers, infinities, NaN and any 32 bits as
  input, memory and settings; in blocks of 0 to 4,096 frames, whole and cut at random.
- Each voice beside others against the same voice alone, and frames against one buffer for each voice.
- The levels of all filter designs against the analogue filters that they stand for.
- The curve of the compressor against the formula of its paper, the ceiling of the limiter with noise far above it, and the pitch of a moving
  delay.
- The state-variable filter with settings that jump through its whole range every few samples: it must not grow loud.
- The module `block`: all forms against each other and against a model that computes in whole numbers of 128 bits, in 13 floating-point modes: flush to zero,
  alternate NaN rules, and the four directions of rounding.
- The resampler with tones: their level, all that does not belong to them, and what folds back; and against its own kernel, computed for each place.
- The filter that follows the speed, and the player with its copies: tones at nine speeds, tones that have no place in the output, glides against the tone itself and against the
  kernel, a new speed at every sample, and the speeds where the copy changes.
- Loops of any length in a recording against the same loops written out, and a voice that joins another one against that one.
- Loops against the same loop written out, and all whole numbers of 16 and 24 bits there and back.
- The reverb's time at low and high tones, its density, its level, and the likeness of its two sides.
- `Head` against the formulas of its paper; `Ears` for left and right, front and back, and the notch that climbs with the height; moves of all of them for clicks.
- The C interface against the Rust one, and what it does with null pointers and wrong voices.
- One voice made new in the middle of the sound, against a run that was left alone and against a new effect.
- A counter in place of the memory allocator, which must not move while sound is processed.
- `tools/faults.py` puts one fault after another into a copy of the library and expects the tests to fail each time. On GitHub the faults are shared
  among twelve runs side by side, and one more run checks that all were found and that every test was made to fail.

<!-- SPDX-License-Identifier: GPL-3.0-only
     Copyright (C) 2026 fxd0h <weimaraner@gmail.com> -->
