# SPDX-License-Identifier: GPL-3.0-only
# Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

"""Makes src/ears_table.rs from measured heads.

The measurements are the SADIE II database, Copyright 2018, University of York, under the Apache License 2.0:
https://www.york.ac.uk/sadie-project/database.html (C. Armstrong, L. Thresh, D. Murphy and G. Kearney, "A Perceptual Evaluation of Individual and
Non-Individual HRTFs: A Case Study of the SADIE II Database", Applied Sciences 8 (11), 2018). Fetch D1_HRIR_SOFA.zip and D2_HRIR_SOFA.zip from
https://zenodo.org/records/12092466 and unpack them. Then, with numpy and h5py:

    python3 tools/ears.py D1_48K_24bit_256tap_FIR_SOFA.sofa D2_48K_24bit_256tap_FIR_SOFA.sofa > src/ears_table.rs

What it does with the right ear of each head:
  1. levels, smoothed over half of the width of a hearing band, and divided by the mean over all directions, which headphones are made to give already;
  2. a response with these levels and the shortest possible delay (minimum phase), cut to 48 samples; the delay itself is kept apart;
  3. the eight filters whose weighted sums come nearest to all of them (singular value decomposition), with all directions and all hearing bands weighing the same;
  4. eight weights and the delay for a grid of 15 by 15 degrees.
The errors go to the standard error output. They are those of the numbers in the table, with straight lines between the places of the grid."""
import sys

import h5py
import numpy as np

SIZE, TAPS, FILTERS, STEP = 512, 48, 8, 15
RATE = 48000
FREQ = np.fft.rfftfreq(SIZE, 1 / RATE)
WIDTH = 24.7 * (4.37 * FREQ / 1000 + 1)  # of a hearing band (Glasberg and Moore, 1990)


def smooth(level, part):
    power = np.concatenate([np.zeros(level.shape[:-1] + (1,)), np.cumsum(level**2, -1)], -1)
    out = np.empty_like(level)
    for i in range(len(FREQ)):
        half = max(part * WIDTH[i] / 2 / FREQ[1], 0.5)
        a, b = max(0, round(i - half)), min(len(FREQ), round(i + half) + 1)
        out[..., i] = np.sqrt((power[..., b] - power[..., a]) / (b - a))
    return out


def shortest(level):
    fold = np.r_[1, np.full(SIZE // 2 - 1, 2), 1, np.zeros(SIZE // 2 - 1)]
    return np.exp(np.fft.rfft(np.fft.irfft(np.log(np.maximum(level, 1e-6)), SIZE) * fold, SIZE))


def bands(level):
    """In dB, for hearing bands from 200 Hz to 16 kHz."""
    number = np.arange(21.4 * np.log10(1 + 0.00437 * 200), 21.4 * np.log10(1 + 0.00437 * 16000))
    edge = (10 ** (number / 21.4) - 1) / 0.00437
    inside = [(FREQ >= a) & (FREQ < b) for a, b in zip(edge[:-1], edge[1:])]
    return np.stack([10 * np.log10(np.mean(level[..., i] ** 2, -1) + 1e-12) for i in inside if i.any()], -1)


def head(path):
    data = h5py.File(path)
    place, answer = data["SourcePosition"][:], data["Data.IR"][:]
    # Toward the right ear is 90 degrees here.
    angle, height = (-place[:, 0]) % 360, place[:, 1]
    keep = np.abs(angle - 5 * np.round(angle / 5)) < 0.01
    angle, height, answer = angle[keep], height[keep], answer[keep]
    share = np.cos(np.radians(height)) + 1e-3
    for ring in np.unique(height):
        share[height == ring] /= np.sum(height == ring)
    # What lies between the rings only serves to look for errors.
    between = np.abs(height - STEP * np.round(height / STEP)) > 0.01
    share[between] = 0
    share /= share.sum()
    spectrum = np.fft.rfft(answer, SIZE)
    level = np.abs(spectrum)
    mean = smooth(np.sqrt(np.einsum("i,iek->k", share, level**2) / 2), 1.0)
    low, high = np.argmin(abs(FREQ - 200)), np.argmin(abs(FREQ - 18000))
    mean[:low], mean[high:] = mean[low], mean[high]
    wanted = smooth(level, 0.5) / mean
    wanted[..., :low] = wanted[..., low : low + 1]

    # The delay is where the measured response fits its shortest form best, below 3 kHz.
    fine = 16
    fit = spectrum * np.conj(shortest(level))
    fit[..., FREQ > 3000] = 0
    delay = np.argmax(np.fft.irfft(fit, SIZE * fine)[..., : 200 * fine], -1) / fine
    delay = delay[:, 1] - delay.min()

    ear = np.fft.irfft(shortest(wanted[:, 1]), SIZE)[:, :TAPS]
    ear[:, -16:] *= np.cos(np.linspace(0, np.pi / 2, 16)) ** 2
    cut = np.fft.rfft(ear, SIZE)
    weight = 1 / np.sqrt(WIDTH)
    weight[FREQ > 17000] *= 0.1
    size = np.sqrt((np.abs(cut * weight) ** 2).sum(-1))
    rows = np.c_[(cut * weight).real, (cut * weight).imag] / size[:, None]
    base = np.linalg.svd(rows * np.sqrt(share)[:, None], full_matrices=False)[2][:FILTERS]
    gains = rows @ base.T * size[:, None]
    count = len(FREQ)
    filters = np.fft.irfft((base[:, :count] + 1j * base[:, count:]) / weight, SIZE)[:, :TAPS]
    # The largest number of each filter is 1.
    top = np.abs(filters).max(-1)
    filters, gains = filters / top[:, None], gains * top

    grid = [[], []]
    for ring in range(-90, 91, STEP):
        for turn in range(0, 360, STEP):
            off = np.abs(height - ring) * 100 + (0 if abs(ring) == 90 else np.abs((angle - turn + 180) % 360 - 180))
            n = np.argmin(off)
            assert off[n] < 1.01, (ring, turn, off[n])
            grid[0].append(gains[n])
            grid[1].append(delay[n])
    filters, gain_table, delays = np.round(filters * 32767), np.round(np.array(grid[0]) * 8192), np.round(np.array(grid[1]) * 256)
    assert np.abs(gain_table).max() < 32768

    # Errors.
    def read(angle, height):
        a, h = angle / STEP, (height + 90) / STEP
        a0, h0 = np.floor(a).astype(int), np.minimum(np.floor(h).astype(int), 11)
        fa, fh = a - a0, h - h0
        across = 360 // STEP
        parts = [((1 - fa) * (1 - fh), h0 * across + a0 % across), (fa * (1 - fh), h0 * across + (a0 + 1) % across)]
        parts += [((1 - fa) * fh, (h0 + 1) * across + a0 % across), (fa * fh, (h0 + 1) * across + (a0 + 1) % across)]
        return sum(w[:, None] * gain_table[i] / 8192 for w, i in parts), sum(w * delays[i] / 256 for w, i in parts)

    got_gain, got_delay = read(angle, height)
    got = np.abs(np.fft.rfft(got_gain @ filters / 32767, SIZE))
    want = bands(wanted[:, 1])
    error = bands(got) - want
    by_share = lambda x: np.sqrt((share * x**2).sum())
    near = (angle > 0) & (angle < 180)
    say = lambda *text: print(*text, file=sys.stderr)
    say(path.split("/")[-1])
    say(f"  level by hearing band, 200 Hz to 16 kHz: rms {by_share(np.sqrt((error**2).mean(-1))):.2f} dB, near ear {np.sqrt((error[near]**2).mean()):.2f}, far ear {np.sqrt((error[~near]**2).mean()):.2f}, 95 % below {np.percentile(abs(error), 95):.2f}")
    off_grid = (angle % STEP > 1) & (angle % STEP < STEP - 1) & ~between
    on_grid = ~off_grid & ~between
    say(f"  on the places of the grid {np.sqrt((error[on_grid]**2).mean()):.2f} dB, between them on a ring {np.sqrt((error[off_grid]**2).mean()):.2f}, between the rings {np.sqrt((error[between]**2).mean()):.2f}")
    say(f"  delay: rms {by_share(got_delay - delay) / RATE * 1e6:.0f} us, 95 % below {np.percentile(abs(got_delay - delay), 95) / RATE * 1e6:.0f} us; longest {delay.max() / RATE * 1e6:.0f} us")
    mirror = {(round(a), round(h)): i for i, (a, h) in enumerate(zip(angle, height))}
    pairs = [(i, mirror[(round(-a) % 360, round(h))]) for i, (a, h) in enumerate(zip(angle, height)) if (round(-a) % 360, round(h)) in mirror]
    one, two = np.array(pairs).T
    say(f"  for comparison, the measured left ear against the measured right ear: {np.sqrt(((bands(wanted[one, 1]) - bands(wanted[two, 0]))**2).mean()):.2f} dB")
    level_difference = lambda right, a, h: right - right[[mirror[(round(-x) % 360, round(y))] for x, y in zip(a, h)]]
    whole = np.array([(round(-a) % 360, round(h)) in mirror for a, h in zip(angle, height)])
    if whole.all():
        e = level_difference(10 * np.log10((got**2)[:, 4:171].mean(-1)), angle, height) - level_difference(10 * np.log10((wanted[:, 1] ** 2)[:, 4:171].mean(-1)), angle, height)
        say(f"  difference between the ears, all bands together: rms {np.sqrt((e**2).mean()):.2f} dB")
    front, back = [np.argmin(np.abs(height) * 100 + np.abs(angle - a)) for a in (0, 180)]
    say(f"  front against back, rms over the bands: measured {np.sqrt(((want[front] - want[back])**2).mean()):.2f} dB, table {np.sqrt(((bands(got[front]) - bands(got[back]))**2).mean()):.2f} dB")
    span = (FREQ > 4500) & (FREQ < 12500)
    for ring in (-45, -30, -15, 0, 15, 30, 45):
        n = np.argmin(np.abs(height - ring) * 100 + np.minimum(angle, 360 - angle))
        deep = lambda x: f"{FREQ[span][np.argmin(x[span])] / 1000:.1f} kHz {20 * np.log10(x[span].min()):6.1f} dB"
        say(f"  in front, height {ring:4}: deepest place from 4.5 to 12.5 kHz measured {deep(wanted[n, 1])}, table {deep(got[n])}")
    return filters.T.astype(int), gain_table.astype(int), delays.astype(int)


def rows(numbers):
    line, out = "", []
    for n in numbers:
        if len(line) + len(str(n)) > 145:
            out.append(line)
            line = ""
        line += f"{n}, "
    return "\n".join("        " + text.rstrip() for text in out + [line])


def main():
    print("""// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! Made by tools/ears.py; do not change it by hand.
//!
//! The numbers are worked out from the SADIE II database, Copyright 2018, University of York, licensed under the Apache License, Version 2.0
//! (<http://www.apache.org/licenses/LICENSE-2.0>), distributed on an "AS IS" basis, without warranties or conditions of any kind. They are changed: levels
//! relative to the mean of all directions, eight filters in place of all responses, a grid of 15 degrees.

/// The right ear of a head. The grid has 13 rings from below to above, each with 24 places from the front over the right.
#[derive(Debug)]
pub struct Table {
    /// Sample after sample at 48 kHz, one number for each filter; 32767 is 1.
    pub filters: [i16; 384],
    /// Place after place, one number for each filter; 8192 is 1.
    pub gains: [i16; 2496],
    /// In 1/256 of a sample at 48 kHz.
    pub delays: [u16; 312],
}
""")
    for name, path in zip(("KU100", "KEMAR"), sys.argv[1:]):
        filters, gains, delays = head(path)
        print(f"#[rustfmt::skip]\npub static {name}: Table = Table {{")
        for part, numbers in (("filters", filters), ("gains", gains), ("delays", delays)):
            print(f"    {part}: [\n{rows(numbers.flatten())}\n    ],")
        print("};")


main()
