// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! `plain`, `fast` and `voices` against each other by bits, over blocks in a row, in every mode.

use crate::common::Random;
use crate::modes::each_mode;
use crate::values::*;
use dspr::block::{biquad, cascade, comb, curve, envelope, one_pole, Block};
use std::array::from_fn;
use std::hint::black_box;

const STREAMS: usize = 400;
const BLOCKS: usize = 12;
/// For 4 and for 8 voices.
const ROUNDS: usize = 240;
const BLOCKS_OF_VOICES: usize = 4;

/// One voice, `fast` against `plain`; then N voices against `plain`. `$make` gives the settings of a voice.
macro_rules! forms {
    ($test:ident, $module:ident, $seed:literal, $state:ty, |$r:ident, $kind:ident| $make:expr, |$begin:ident, $k:ident| $new_state:expr,
     |$x:ident, $c:ident, $s:ident| $plain:expr, $fast:expr, |$xs:ident, $cs:ident, $ss:ident| $voices:expr) => {
        #[test]
        fn $test() {
            fn many<const N: usize>() {
                each_mode(stringify!($test), |mode| {
                    let ($r, mut tally) = (&mut Random($seed + N as u64), Tally::default());
                    for round in 0..ROUNDS {
                        let $kind = round % KINDS;
                        let settings = from_fn::<_, N, _>(|_| $make);
                        let mut together: [$state; N] = from_fn(|_| {
                            let ($begin, $k) = (&mut *$r, $kind);
                            $new_state
                        });
                        let mut alone = together;
                        for _ in 0..BLOCKS_OF_VOICES {
                            let mut x: [Block; N] = from_fn(|_| values($r, $kind));
                            let mut y = x;
                            mode.run(|| {
                                let ($xs, $cs, $ss) = (x.each_mut(), black_box(&settings), together.each_mut());
                                $voices;
                                for v in 0..N {
                                    let ($x, $c, $s) = (&mut y[v], black_box(&settings[v]), &mut alone[v]);
                                    $plain;
                                }
                            });
                            tally.compare("output", x.as_flattened(), y.as_flattened());
                            tally.compare("state", together.as_flattened(), alone.as_flattened());
                        }
                    }
                    tally.print(&format!("{}, {N} voices, {}", stringify!($module), mode.name));
                });
            }
            each_mode(stringify!($test), |mode| {
                let ($r, mut tally) = (&mut Random($seed), Tally::default());
                for stream in 0..STREAMS {
                    let $kind = stream % KINDS;
                    let settings = $make;
                    let mut state = {
                        let ($begin, $k) = (&mut *$r, $kind);
                        $new_state
                    };
                    let mut other = state;
                    for _ in 0..BLOCKS {
                        let mut x: Block = values($r, $kind);
                        let mut y = x;
                        mode.run(|| {
                            let ($x, $c, $s) = (&mut x, black_box(&settings), &mut state);
                            $fast;
                            let ($x, $c, $s) = (&mut y, black_box(&settings), &mut other);
                            $plain;
                        });
                        tally.compare("output", &x, &y);
                        tally.compare("state", &state, &other);
                    }
                }
                tally.print(&format!("{}, {}", stringify!($module), mode.name));
            });
            many::<4>();
            many::<8>();
            many::<12>();
        }
    };
}

forms!(
    block_biquad,
    biquad,
    11,
    biquad::State,
    |r, kind| coefficients(r, kind),
    |r, kind| values(r, kind),
    |x, c, s| biquad::plain(x, c, s),
    biquad::fast(x, c, s),
    |x, c, s| biquad::voices(x, c, s)
);
forms!(
    block_cascade,
    cascade,
    12,
    cascade::State,
    |r, kind| coefficients(r, kind),
    |r, kind| values(r, kind),
    |x, c, s| cascade::plain(x, c, s),
    cascade::fast(x, c, s),
    |x, c, s| cascade::voices(x, c, s)
);
forms!(
    block_one_pole,
    one_pole,
    13,
    one_pole::State,
    |r, kind| [setting(r, kind, 1.0), setting(r, kind, 1.0)],
    |r, kind| values(r, kind),
    |x, c, s| one_pole::plain(x, c[0], c[1], s),
    one_pole::fast(x, c[0], c[1], s),
    |x, c, s| one_pole::voices(x, &c.map(|c| c[0]), &c.map(|c| c[1]), s)
);
forms!(
    block_envelope,
    envelope,
    14,
    envelope::State,
    |r, kind| envelope_settings(r, kind),
    |r, kind| values(r, kind),
    |x, c, s| envelope::plain(x, c, s),
    envelope::fast(x, c, s),
    |x, c, s| envelope::voices(x, c, s)
);

/// Factors mostly from 0 to 1, a floor mostly in reach of the values.
pub fn envelope_settings(r: &mut Random, kind: usize) -> envelope::Settings {
    let mut factor = || if r.below(3) == 0 { value(r, kind) } else { 1.0 - r.unit().abs() * 0.1 };
    let (attack, release) = (factor(), factor());
    let floor = match r.below(4) {
        0 => 1e-17,
        1 => 0.0,
        _ => value(r, kind).abs() * 0.5,
    };
    envelope::Settings { attack, release, floor }
}

fn ring(r: &mut Random, kind: usize) -> comb::Ring {
    from_fn(|_| if kind == 0 { 0x3000 + r.below(0xC00) as u16 } else { r.bits() as u16 })
}

#[test]
fn block_comb() {
    each_mode("comb", |mode| {
        let (r, mut tally) = (&mut Random(15), Tally::default());
        for stream in 0..STREAMS {
            let kind = stream % KINDS;
            let gain = setting(r, kind, 0.9);
            let mut state = ring(r, kind);
            let mut other = state;
            for _ in 0..BLOCKS {
                let tap = tap(r);
                let mut x: Block = values(r, kind);
                let mut y = x;
                let (i, j) = mode.run(|| (comb::fast(&mut x, tap, gain, &mut state), comb::plain(&mut y, tap, gain, &mut other)));
                assert_eq!(i, j);
                tally.compare("output", &x, &y);
                assert_eq!(state, other, "ring");
            }
        }
        tally.print(&format!("comb, {}", mode.name));
    });
}

#[test]
fn block_comb_voices() {
    fn many<const N: usize>() {
        each_mode("comb", |mode| {
            let (r, mut tally, mut rounds) = (&mut Random(16 + N as u64), Tally::default(), [0; 2]);
            for round in 0..ROUNDS {
                let kind = round % KINDS;
                let gains: [f32; N] = values(r, if kind < 2 { 0 } else { kind });
                let mut together: [comb::Ring; N] = from_fn(|_| ring(r, kind));
                let mut alone = together;
                for _ in 0..BLOCKS_OF_VOICES {
                    // Half of the time all voices have the same slot, which takes another path.
                    let (slot, shared) = (r.below(8) as f32, r.below(2) == 0);
                    rounds[shared as usize] += 1;
                    let taps: [f32; N] = from_fn(|_| if shared { slot + r.unit().abs() * 0.999 } else { tap(r) });
                    let mut x: [Block; N] = from_fn(|_| values(r, kind));
                    let mut y = x;
                    mode.run(|| {
                        let whole = comb::voices(x.each_mut(), &taps, &gains, together.each_mut());
                        (0..N).for_each(|v| assert_eq!(whole[v], comb::plain(&mut y[v], taps[v], gains[v], &mut alone[v])));
                    });
                    tally.compare("output", x.as_flattened(), y.as_flattened());
                    assert_eq!(together, alone, "rings");
                }
            }
            assert!(rounds[0] > 100 && rounds[1] > 100);
            tally.print(&format!("comb, {N} voices, {}", mode.name));
        });
    }
    many::<4>();
    many::<8>();
    many::<12>();
}

#[test]
fn block_curve() {
    each_mode("curve", |mode| {
        let (r, mut tally) = (&mut Random(17), Tally::default());
        for n in 0..60_000 {
            let drawn = drawn(r, n % KINDS);
            let (curve, x) = (drawn.curve(), drawn.2);
            let (a, b) = mode.run(|| (curve::fast(&curve, x), curve::plain(&curve, x)));
            tally.compare("value", &[a], &[b]);
        }
        tally.print(&format!("curve, {}", mode.name));
    });
}
