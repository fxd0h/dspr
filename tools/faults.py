# SPDX-License-Identifier: GPL-3.0-only
# Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

"""Shows that the tests can fail: puts one fault at a time into a copy of the library and expects the named tests to fail.
The sources are not changed; the copy lies in the target folder. Names of files after the
command limit it to faults in these. A test that no fault makes fail is reported too.

The work can be shared by several runs side by side. --part I/N does the I-th of N parts of the faults and
--seen FILE writes down what it saw. --together FILE... reads these notes, and fails unless all parts are there,
all faults were run and found, and every test was made to fail by one of them."""
import argparse
import json
import os
import pathlib
import platform
import re
import shutil
import subprocess
import sys

HERE = pathlib.Path(__file__).resolve().parent.parent
TARGET = pathlib.Path(os.environ.get("CARGO_TARGET_DIR", HERE / "target"))
COPY = TARGET / "faults" / "copy"
ARM = platform.machine().lower() in ("arm64", "aarch64")
# File, old text (its first place), new text, tests that must fail.
FAULTS = [
    ("biquad.rs", "let y = m1.fused(y1, m2.fused(y2, w));", "let y = m2.fused(y2, m1.fused(y1, w));", ["biquad", "every_length_to_4096"]),
    ("biquad.rs", "(x2, x1, y2, y1) = (x1, x, y1, y);", "(x2, x1, y2, y1) = (x1, x, y1, x);", ["biquad", "biquad_designs_have_the_levels_of_their_analogue_filters"]),
    ("biquad.rs", "for (to, v) in past.iter_mut().zip([x1, x2, y1, y2])", "for (to, v) in past.iter_mut().zip([x1, x2, y1])", ["biquad"]),
    ("one_pole.rs", "self.a[v] * frame[v])", "self.a[v] * frame[v] * 1.0000001)", ["one_pole", "the_bits_are_the_written_ones"]),
    ("one_pole.rs", "        y.store(last);\n", "", ["one_pole"]),
    ("envelope.rs", "p.pick_ge(x, release, attack)", "x.pick_ge(p, release, attack)", ["envelope"]),
    ("envelope.rs", "V::<N>::load(frame).abs()", "V::<N>::load(frame)", ["envelope", "envelope_leaves_one_percent_after_its_times"]),
    ("envelope.rs", "-2.0 * LOG2_10 / samples", "-2.1 * LOG2_10 / samples", ["envelope_leaves_one_percent_after_its_times"]),
    ("comb.rs", "self.whole[v] < 4", "self.whole[v] < 3", ["comb", "comb_delays_by_the_samples_that_were_asked_for"]),
    ("comb.rs", "at.wrapping_sub(self.whole[v] + 1)", "at.wrapping_sub(self.whole[v] + 2)", ["comb", "comb_delays_by_the_samples_that_were_asked_for"]),
    ("comb.rs", "if whole < longest {", "if whole <= longest + 1 {", ["comb_keeps_the_delay_in_its_range"]),
    ("comb.rs", "        self.rings.fill(0.0);\n", "", ["comb"]),
    ("curve.rs", "let u = u.pick_ge(all(1.0), all(1.0), u);", "", ["curve"]),
    ("curve.rs", "let y = x.pick_ge(first[0], y, first[1]);", "", ["curve"]),
    ("curve.rs", "two[0][0] >= two[1][0]", "two[0][0] > two[1][0]", ["curve_refuses_points_that_make_none"]),
    ("curve.rs", "let by = fused(t, y1 - cy, cy);", "let by = cy;", ["curve", "curve_is_the_arc_of_its_three_points"]),
    ("frames.rs", "*frame = core::array::from_fn(|v| from[v][done + n]);", "*frame = core::array::from_fn(|v| from[v][n]);", ["biquad", "comb"]),
    ("lanes.rs", "if away { bits + 1 } else { bits - 1 }", "bits", ["fused_in_steps_is_one_rounding"]),
    ("math.rs", "506.0, 420.0, 342.0, 272.0, 210.0, 156.0, 110.0,", "110.0,", ["close_to_the_functions_of_the_system"]),
    ("design.rs", "/ 40.0)", "/ 40.1)", ["biquad_designs_have_the_levels_of_their_analogue_filters", "the_bits_are_the_written_ones"]),
    ("design.rs", "limited(freq / rate, 1e-4, 0.4999)", "limited(freq / rate, 1e-9, 0.6)", ["strange_settings_give_filters_that_do_not_grow"]),
    ("design.rs", "rise: 2.0 * half * half", "rise: (1.0 - cos(w)) as f32 as f64 * 1.02", ["low_frequencies_miss_by_no_more_than_documented"]),
    ("design.rs", "let pole = exp(-angle(rate, freq)) as f32;", "let pole = exp(-angle(rate, freq * 1.01)) as f32;", ["one_pole_halves_its_steady_level_when_it_should"]),
    ("ramp.rs", "const REST: f32 = -0.0;", "const REST: f32 = 0.0;", ["gain"]),
    ("ramp.rs", "count = count.min(self.left[voice] as usize - 1);", "count = count.min(self.left[voice] as usize);", ["svf", "gain", "mixer"]),
    ("ramp.rs", "(to - self.now[k][voice]) / samples as f32", "(to - self.now[k][voice]) / (samples + 1) as f32", ["gain_and_mixer_do_what_they_say"]),
    ("svf.rs", "a3.fused(v3, a2.fused(*s1, *s2))", "a2.fused(*s1, a3.fused(v3, *s2))", ["svf", "the_bits_are_the_written_ones"]),
    ("svf.rs", "*s1 = two.fused(v1, zero.sub(*s1));", "*s1 = v1;", ["svf"]),
    ("svf.rs", "set.now.iter_mut().zip([g, k, m0, m1, m2]).for_each(|(to, v)| v.store(to));", "", ["svf"]),
    ("design.rs", "sin(w) / cos(w) * bend", "w * bend", ["svf_designs_have_the_levels_of_their_analogue_filters"]),
    ("design.rs", "let w = PI * limited(freq / rate, 1e-6, 0.4999);", "let w = PI * limited(freq / rate, 1e-3, 0.4999);", ["svf_designs_have_the_levels_of_their_analogue_filters"]),
    ("gain.rs", "[cos(angle) as f32, sin(angle) as f32]", "[1.0 - (angle / 1.5707963) as f32, sin(angle) as f32]", ["gain_and_mixer_do_what_they_say"]),
    ("gain.rs", "part[v] += part[v + half];", "part[v] = part[v] + part[v + half] + 0.0 * part[0];", ["mixer"]),
    ("delay.rs", "if at < GUARD {", "if at < GUARD - 5 {", ["delay"]),
    ("delay.rs", "        self.length - 6\n", "        self.length - 5\n", ["delay_is_exact_at_whole_samples_and_close_between"]),
    ("delay.rs", "let c1 = L::splat(0.5).mul(c.sub(a));", "let c1 = L::splat(0.5).mul(c.sub(b));", ["delay", "delay_is_exact_at_whole_samples_and_close_between"]),
    ("compressor.rs", "let t = width.pick_ge(t, t, width);", "", ["compressor", "compressor_follows_its_curve"]),
    ("compressor.rs", "octaves(knee) / 2.0", "octaves(knee)", ["compressor_follows_its_curve"]),
    ("limiter.rs", "least = min(least, need);", "least = need;", ["limiter", "limiter_holds_its_ceiling_and_leaves_quiet_sound_alone"]),
    ("limiter.rs", "let y = y.pick_ge(ceiling, ceiling, y);", "", ["limiter"]),
    ("limiter.rs", "(least, sum) = (one, zero);", "least = one;", ["limiter", "limiter_holds_its_ceiling_and_leaves_quiet_sound_alone"]),
    ("limiter.rs", "load(&sound[next]).mul(gain)", "load(&sound[next]).mul(r)", ["limiter", "limiter_turns_down_before_the_peak"]),
    ("resampler.rs", "while self.taken > self.piece.len()", "while self.taken > self.piece.len() + 1", ["resampler_loops"]),
    ("resampler.rs", "let ahead = ((room + 1) << 32) - 1 - walk.place;", "let ahead = ((room + 2) << 32) - 1 - walk.place;", ["resampler"]),
    ("resampler.rs", "walk.iter().all(|other| *other == walk[0])", "walk.iter().all(|other| other.speed == walk[0].speed)", ["resampler"]),
    ("resampler.rs", "rows[if SAME { 0 } else { k }]", "rows[0]", ["resampler", "resampler_loops"]),
    ("resampler.rs", "self.early.copy_within(length..length + taps, 0);", "self.early.copy_within(taps..2 * taps, 0);", ["resampler_loops"]),
    ("resampler.rs", "1 => (self.speed, self.left) = (self.target, 0),", "1 => self.left = 0,", ["resampler", "resampler_loops"]),
    ("resampler.rs", "self.place &= 0xFFFF_FFFF;", "self.place &= 0xFFFF_0000;", ["resampler", "resampler_moves_its_pitch_without_clicks"]),
    ("kernel.rs", "half / speed, beta", "half, beta", ["no_speed_folds_tones_back", "a_glide_of_speed_adds_nothing", "a_glide_through_the_copies_adds_nothing"]),
    ("kernel.rs", "let edge = (wide - row.len()) / 2;", "let edge = 0;", ["every_speed_has_its_whole_band", "the_speed_may_change_at_every_sample"]),
    ("kernel.rs", "first: Kernel::new(taps, steps, half, beta)", "first: Kernel::new(taps, steps, half / highest, beta)", ["a_high_limit_costs_nothing_at_normal_speed"]),
    ("kernel.rs", "max(1) - 1) << shift) as u32", "max(1) - 1) << (shift - 1)) as u32", ["nothing_jumps_where_the_copy_changes"]),
    ("kernel.rs", ".min(1 << 30) as usize + 1", ".min(1 << 30) as usize + 2", ["resampler", "player"]),
    ("kernel.rs", "weights.map(|w| 0.5 * w / sum)", "weights.map(|w| 0.49 * w / sum)", ["a_recording_has_its_whole_band_at_every_speed"]),
    ("player.rs", "(walk.place, walk.speed, walk.left) = (0, walk.target, 0);", "self.walk.iter_mut().for_each(|walk| (walk.place, walk.speed, walk.left) = (0, walk.target, 0));", ["restart_player"]),
    ("player.rs", "(walk.place, walk.speed, walk.left) = (0, walk.target, 0);", "walk.place = 0;", ["restart_player"]),
    ("c_api.rs", "            Player::reset_voice(self, voice);\n", "", ["c_makes_one_voice_new"]),
    ("player.rs", "let m = 2 * (n as i64 - GUARD as i64);", "let m = 2 * (n as i64 - GUARD as i64) + 1;", ["a_recording_has_its_whole_band_at_every_speed"]),
    ("player.rs", "const CALM: usize = 1408;", "const CALM: usize = 200;", ["a_loop_in_a_recording_is_that_loop_written_out"]),
    ("player.rs", "- CHANGE) << 4) as u32", "- CHANGE) << 3) as u32", ["nothing_jumps_where_the_copy_changes"]),
    ("player.rs", "place: walk.place & ((1 << 35) - 1), ..*walk", "place: 0, ..*walk", ["player"]),
    ("player.rs", "(end.speed, if moving { lead.left - now as u32 } else { 0 })", "(end.speed, if moving { lead.left } else { 0 })", ["player", "a_glide_through_the_copies_adds_nothing"]),
    ("player.rs", "(GUARD + 127) * ((1 << (top - level)) - 1)", "0", ["a_loop_in_a_recording_is_that_loop_written_out"]),
    ("player.rs", "            calm + (place - calm) % around\n", "            calm + (place - calm) % around + ONE / 4\n", ["a_loop_of_any_length_is_as_clean", "a_recording_has_its_whole_band_at_every_speed"]),
    ("player.rs", "if length < SHORT { 8 * length } else { length }", "8 * length", ["the_memory_of_a_recording_does_not_jump"]),
    ("player.rs", "{ end - length + (place - end) % length }", "{ (place - end) % length }", ["a_place_is_a_sample_of_the_sound"]),
    ("player.rs", "self.walk[voice].place = place.min(1 << 62);", "self.walk[voice].place = place & !0xFFFF_FFFF;", ["a_second_voice_starts_in_step"]),
    ("player.rs", "self.walk[voice].speed as f64", "self.walk[voice].target as f64", ["a_second_voice_starts_in_step"]),
    ("kernel.rs", "(self.above, self.part) == (span.above, part)", "self.above == span.above", ["resampler", "player"]),
    ("kernel.rs", "self.make(tables, row + 1);", "self.make(tables, row);", ["resampler", "resampler_loops", "player"]),
    ("c_api.rs", "            Player::go_to_place(self, voice, place);\n", "", ["c_gives_the_bits_of_rust"]),
    ("resampler.rs", "half / made_for, beta", "half, beta", ["resampler_does_not_fold_high_tones_back"]),
    ("resampler.rs", "between([d, c, b, a]", "between([d, b, c, a]", ["resampler", "resampler_loops"]),
    ("kernel.rs", "*w /= sum)", "*w /= sum.sqrt())", ["resampler_keeps_tones_and_adds_little"]),
    ("kernel.rs", "bessel(beta * (1.0", "bessel(0.5 * beta * (1.0", ["resampler_is_close_to_its_kernel", "resampler_keeps_tones_and_adds_little"]),
    ("math.rs", "(0..12).rev().fold(0.0, |sum, k| 1.0", "(0..5).rev().fold(0.0, |sum, k| 1.0", ["close_to_the_functions_of_the_system"]),
    ("samples.rs", "if x.is_nan() { 0.0 }", "if x.is_nan() { 1.0 }", ["samples_come_back_as_they_were"]),
    ("samples.rs", "const SCALE_24: f64 = 8_388_608.0;", "const SCALE_24: f64 = 8_388_607.0;", ["samples_come_back_as_they_were"]),
    ("space.rs", "let most = 0.95 * sound;", "let most = 2.0 * sound;", ["distance_and_pitch_follow_their_formulas"]),
    ("all_pass.rs", "from + 4 > self.length", "from > self.length", ["all_pass"]),
    ("all_pass.rs", "frame[v] = fused(-self.gain[v], new, old);", "frame[v] = fused(-self.gain[v], frame[v], old);", ["all_pass", "all_pass_passes_all"]),
    ("reverb.rs", "exp10(-3.0 * seconds / time)", "exp10(-2.7 * seconds / time)", ["reverb_lasts_as_long_as_it_should"]),
    ("reverb.rs", "let (p, q) = (1.0 - r * turn, 1.0 - r);", "let (p, q) = (1.0 - r * turn * 0.7, 1.0 - r);", ["reverb_lasts_as_long_as_it_should"]),
    ("reverb.rs", "for (apart, first) in [4, 2, 1]", "for (apart, first) in [4, 2]", ["reverb_is_dense_wide_and_level"]),
    ("reverb.rs", "(s[k], s[k + apart]) = (s[k].add(s[k + apart]), s[k].sub(s[k + apart]));", "(s[k], s[k + apart]) = (s[k].add(s[k + apart]), s[k + apart].add(s[k]));", ["reverb_takes_any_settings"]),
    ("reverb.rs", "values[k].store(&mut set.now[k][first..]);", "values[k].store(&mut set.now[k / 2][first..]);", ["reverb"]),
    ("head.rs", "1.0 + angle - FRAC_PI_2", "1.0 - toward", ["head_is_the_ball_of_its_paper"]),
    ("delay_line.rs", "self.at - self.keep..self.at, 0", "self.at - self.keep + 1..self.at, 0", ["head", "ears"]),
    ("delay_line.rs", "let keep = reach + STEP;", "let keep = reach;", ["head", "ears"]),
    ("delay_line.rs", "let mut skip = (u64::from(done) - step) as usize;", "let mut skip = 0;", ["head", "ears"]),
    ("delay_line.rs", "pub const SLOW: f32 = 1.0 / 128.0;", "pub const SLOW: f32 = 1.0 / 16.0;", ["line_between_two_readings_is_close"]),
    ("ramp.rs", "fused(done, self.step[k][voice], self.from[k][voice])", "self.from[k][voice]", ["head_moves_without_clicks", "ears_move_without_clicks"]),
    ("reverb.rs", "end - from >= 4)", "end - from >= 1)", ["reverb"]),
    ("reverb.rs", "starts[k][side] = (*at + from + done)", "starts[k][side] = (*at + done)", ["reverb"]),
    ("ears.rs", "if (right >= 0.0) == (ear == 1)", "if ear == 1", ["ears_tell_the_directions_apart"]),
    ("ears.rs", "let height = if sound { 90.0 - degrees(up / length) } else { 0.0 };", "let height = 0.0;", ["ears_tell_the_directions_apart"]),
    ("ears.rs", "* narrow / stretch\n", "* narrow\n", ["ears_tell_the_directions_apart"]),
    ("ears.rs", "self.past.copy_within(self.at - keep..self.at, 0);", "self.past.copy_within(self.at - keep + 1..self.at, 0);", ["ears", "ears_share_filters"]),
    ("ears.rs", "later[k].fill(0.0);", "", ["ears"]),
    ("ears.rs", "if back >= t && back - t < K {", "if back > t && back - t < K {", ["ears"]),
    ("space.rs", "[right, cross(right, front), front]", "[right, up, front]", ["listener_who_turns_hears_the_sound_turn"]),
    ("lanes.rs", "const EXP_LAST: f32 = EXP_TERMS[5];", "const EXP_LAST: f32 = 0.0;", ["logarithm_and_power_are_close_and_the_same_in_both_forms"]),
    ("lanes.rs", "$dup_i(super::ROOT_HALF)", "$dup_i(0x3F80_0000)", ["logarithm_and_power_are_close_and_the_same_in_both_forms"]) if ARM else None,
    ("c_api.rs", "            _ => return core::ptr::null_mut(),\n        };", "            _ => Box::new(Of::<_, 1>($effect::<1>::new($($arg),*))),\n        };", ["wrong_calls_do_nothing"]),
    ("c_api.rs", "voice < N && self.0.take", "self.0.take", ["c_gives_the_bits_of_rust"]),
    ("effect.rs", "let mut part = [[0.0; N]; PART];", "let mut part = vec![[0.0; N]; PART];", ["processing_does_not_allocate"]),
    ("biquad.rs", "self.past.iter_mut().for_each(|past| past[voice] = 0.0);", "self.past = [[0.0; N]; 4];", ["restart_biquad"]),
    ("svf.rs", "self.set.finish_voice(voice);", "self.set.finish();", ["restart_svf"]),
    ("one_pole.rs", "self.last[voice] = 0.0;", "self.last = [0.0; N];", ["restart_one_pole"]),
    ("envelope.rs", "self.level[voice] = 0.0;", "", ["restart_envelope"]),
    ("comb.rs", "self.rings[voice * self.length..][..self.length].fill(0.0);", "self.rings.fill(0.0);", ["restart_comb"]),
    ("all_pass.rs", "self.rings[voice * self.length..][..self.length].fill(0.0);", "self.rings[voice..][..self.length].fill(0.0);", ["restart_all_pass"]),
    ("delay.rs", "self.rings[voice * length..][..length].fill(0.0);", "self.rings[voice..][..length].fill(0.0);", ["restart_delay"]),
    ("gain.rs", "self.set.finish_voice(voice);", "", ["restart_gain"]),
    ("gain.rs", "self.set.finish_voice(voice); // every output of this voice", "self.set.finish();", ["restart_matrix"]),
    ("compressor.rs", "self.level[voice] = 0.0;", "self.level = [0.0; N];", ["restart_compressor"]),
    ("compressor.rs", "if !self.linked {", "if true {", ["restart_linked"]),
    ("limiter.rs", "self.needs.iter_mut().for_each(|frame| frame[voice] = 1.0);", "", ["restart_limiter"]),
    ("limiter.rs", "if !self.linked {", "if true {", ["restart_linked"]),
    ("reverb.rs", ".step_by(wide).for_each", ".step_by(1).for_each", ["restart_reverb"]),
    ("reverb.rs", "self.low.iter_mut().for_each(|low| low[voice] = 0.0);", "", ["restart_reverb"]),
    ("resampler.rs", "self.past[voice * self.taps..][..self.taps].fill(0.0);", "", ["restart_resampler"]),
    ("head.rs", "self.lines.clear_voice(voice);", "self.lines.clear();", ["restart_head"]),
    ("ears.rs", "self.lines.clear_voice(voice);", "self.lines.clear();", ["restart_ears"]),
    ("delay_line.rs", "self.rows[voice * self.length..][..self.length].fill(0.0);", "", ["restart_head", "restart_ears"]),
    ("c_api.rs", "self.0.restart(voice);", "", ["c_makes_one_voice_new"]),
    ("c_api.rs", "[space::Fall::Inverse, space::Fall::Linear,", "[space::Fall::Linear, space::Fall::Inverse,", ["c_converts_and_places_as_rust_does"]),
    ("compressor.rs", 'assert!(voice < N, "there is no such voice");', "", ["restart_of_a_voice_that_is_not_there"]),
]
FAULTS += [
    ("loudness.rs", "let y = m1.fused(y1, m2.fused(y2, b0.fused(x, b1.fused(x1, b2.mul(x2)))));", "let y = m2.fused(y2, m1.fused(y1, b0.fused(x, b1.fused(x1, b2.mul(x2)))));", ["loudness_fast_and_plain_give_the_same_bits"]),
    ("loudness.rs", "        sum.store(&mut meter.sum);\n", "", ["loudness_fast_and_plain_give_the_same_bits", "tech_3341_steady_tones_read_their_level"]),
    ("loudness.rs", "fold(0.0, |e, (w, s)| e + f64::from(*w) * f64::from(*s))", "fold(0.0, |e, (_, s)| e + f64::from(*s))", ["tech_3341_five_channels_have_their_weights", "loudness_bits_are_the_written_ones"]),
    ("loudness.rs", "let gate = all.energy / all.count as f64 * part;", "let gate = all.energy / all.count as f64 * part * 0.0;", ["tech_3341_the_gates_leave_out_the_quiet_parts", "tech_3342_the_range_of_tones"]),
    ("loudness.rs", "match self.integrated.gated(0.1)", "match self.integrated.gated(1.0)", ["tech_3341_the_gates_leave_out_the_quiet_parts"]),
    ("loudness.rs", "at(95) - at(10)", "at(100) - at(0)", ["loudness_is_close_to_every_block_kept_in_f64"]),
    ("loudness.rs", "-0.691 + 10.0 * LOG10_2", "-0.69 + 10.0 * LOG10_2", ["loudness_bits_are_the_written_ones"]),
    ("loudness.rs", "self.past.iter_mut().for_each(|past| past[channel] = 0.0);", "", ["loudness_a_channel_made_new_and_a_meter_made_new"]),
    ("loudness.rs", "        self.steps.fill(0.0);\n", "", ["loudness_a_channel_made_new_and_a_meter_made_new"]),
    ("loudness.rs", "let mut sum = V::<N>::load(&meter.sum);", "let mut sum = V::<N>::splat(0.0);", ["loudness_does_not_depend_on_where_the_blocks_are_cut", "loudness_fast_and_plain_give_the_same_bits"]),
    ("loudness.rs", "assert!(settings.step > 0 && ", "assert!(", ["loudness_refuses_an_empty_step"]),
    ("loudness.rs", "None => f64::NEG_INFINITY,", "None => -70.0,", ["silence_has_no_loudness"]),
]
# The module `block` and its tests exist on ARM64 only. A path from `..` on is a fault in the tests' own model.
BLOCK_FAULTS = [
    ("biquad.rs", "self.y = add4(h, l);", "self.y = add4(h, h);", ["block_biquad", "block_biquad_is_exact", "block_biquad_impulse_response", "block_bits_are_the_written_ones"]),
    ("biquad.rs", "let l = fused4_lane3(k[6], self.y, l);", "let l = add4(mul4(k[6], vdupq_laneq_f32::<3>(self.y)), l);", ["block_biquad", "block_biquad_is_exact"]),
    ("cascade.rs", "*far = fused_less(c.b2, x, mul(y, c.a2));", "*far = fused(y, neg(c.a2), mul(c.b2, x));", ["block_cascade", "block_cascade_is_exact"]),
    ("cascade.rs", "near = fused_sub2(y, a1, fused2(x, b1, far));", "near = fused_sub2(y, b1, fused2(x, b1, far));", ["block_cascade", "block_cascade_is_two_filters_in_a_row", "block_bits_are_the_written_ones"]),
    ("cascade.rs", "far = fused2(b2, x, mul2(y, m2));", "far = fused2(y, m2, mul2(b2, x));", ["block_cascade", "block_cascade_is_exact"]),
    ("cascade.rs", "        return plain(buffer, c, state);\n", "", ["block_cascade", "block_cascade_is_exact"]),
    ("cascade.rs", "            plain(buffers[v], &c[v], states[v]);\n        }\n        return;\n", "            let _ = v;\n        }\n", ["block_cascade"]),
    ("cascade.rs", "fused_sub4(y, a1, fused4(w, b1, s4))", "fused_sub4(y, a1, fused4(w, b1, s2))", ["block_cascade", "block_bits_are_the_written_ones"]),
    ("cascade.rs", "fused4(b2, w, mul4(y, m2))", "add4(mul4(b2, w), mul4(y, m2))", ["block_cascade"]),
    ("one_pole.rs", "self.y = fused4_lane3(wy, self.y, s);", "self.y = fused4_lane2(wy, self.y, s);", ["block_one_pole", "block_one_pole_is_exact", "block_one_pole_impulse_response"]),
    ("one_pole.rs", "let z = neg(o);", "let z = o;", ["block_one_pole_is_exact"]),
    ("one_pole.rs", "    *state = r.state();", "    drop(std::hint::black_box(vec![1u8]));\n    *state = r.state();", ["block_functions_do_not_allocate"]),
    ("envelope.rs", "let c = select(mask_ge(p, x[i]), release, attack);", "let c = select(mask_ge(x[i], p), release, attack);", ["block_envelope", "block_envelope_is_exact", "block_envelope_leaves_one_percent_after_its_times"]),
    ("envelope.rs", "vbslq_f32(vcgeq_f32(p, x), release, attack)", "vbslq_f32(vcgtq_f32(p, x), attack, release)", ["block_envelope", "block_bits_are_the_written_ones"]),
    ("envelope.rs", "vcgeq_f32(p, floor)", "vcgtq_f32(p, floor)", ["block_envelope_is_silent_below_its_floor"]),
    ("comb.rs", "let t1 = r[(TAP + 1 + $n) % 8];", "let t1 = r[(TAP + 7 + $n) % 8];", ["block_comb", "block_comb_is_exact"]),
    ("comb.rs", "let t0 = r[(TAP + $n) % 8];", "let t0 = r[(TAP + 1 + $n) % 8];", ["block_comb_is_a_delay_without_feedback"]),
    ("comb.rs", "let t1 = r[(TAP + 1 + $from + $n) % 8];", "let t1 = r[(TAP + $from + $n) % 8];", ["block_comb_voices", "block_bits_are_the_written_ones"]),
    ("curve.rs", "let v = if u < 0.0 { 0.0 } else { v };\n        fused", "fused", ["block_curve", "block_curve_is_exact"]),
    ("curve.rs", "fused(v, vget_lane_f32::<1>(ab), vget_lane_f32::<1>(a))", "fused(v, vget_lane_f32::<0>(ab), vget_lane_f32::<1>(a))", ["block_curve_passes_its_points_and_is_a_line_with_middle_controls"]),
    ("curve.rs", "        q = corner(x, first[0], last[0]);\n", "", ["block_curve", "block_curve_is_exact"]),
    ("curve.rs", "        1\n    }\n}", "        self.points.len() - 1\n    }\n}", ["block_curve_at_its_borders", "block_curve_is_exact"]),
    ("curve.rs", "controls.len() >= points.len() - 1", "controls.len() + 1 >= points.len() - 1", ["block_curve_at_its_borders"]),
    ("ops.rs", "0x477F_E000", "0x4780_0000", ["block_ring_holds_every_size"]),
    ("ops.rs", "matches!(mode >> 22 & 3, 0 | 3)", "matches!(mode >> 22 & 3, 0..=2)", ["block_cascade", "block_cascade_is_exact"]),
    ("../../tests/block/model.rs", "(true, false) => Flush::Before,", "(true, false) => Flush::After,", ["block_model_agrees_with_the_processor"]),
]
if ARM:
    FAULTS += [("block/" + file, old, new, expected) for file, old, new, expected in BLOCK_FAULTS]
FAULTS = [fault for fault in FAULTS if fault]

options = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
options.add_argument("files", nargs="*", help="only the faults in these files of src")
options.add_argument("--part", default="1/1", help="I/N: the I-th of N parts")
options.add_argument("--seen", help="write what was run and seen to this file")
options.add_argument("--together", nargs="+", metavar="FILE", help="judge the notes of all parts")
options = options.parse_args()
part, parts = (int(x) for x in options.part.split("/"))
if not 1 <= part <= parts:
    sys.exit(f"there is no part {options.part}")

if options.together:
    notes = [json.loads(pathlib.Path(name).read_text(encoding="utf-8")) for name in options.together]
    wanted = list(range(1, notes[0]["of"] + 1))
    if sorted(note["part"] for note in notes) != wanted or any(note["of"] != len(wanted) for note in notes):
        sys.exit(f"parts {sorted(note['part'] for note in notes)} are here, wanted {wanted}")
    run_count = sum(note["run"] for note in notes)
    missed = sum(note["missed"] for note in notes)
    never = sorted({test for note in notes for test in note["tests"]} - {test for note in notes for test in note["seen"]})
    print(f"{run_count} of {len(FAULTS)} faults run, {missed} not seen; tests that no fault made fail: {', '.join(never) or 'none'}")
    sys.exit(bool(missed or never or run_count != len(FAULTS)))


def run():
    env = dict(os.environ, CARGO_TARGET_DIR=str(TARGET / "faults" / "target"))
    r = subprocess.run([os.environ.get("CARGO", "cargo"), "test", "--no-fail-fast", "--lib", "--tests", "--features", "c-api,block"], cwd=COPY, env=env, capture_output=True, text=True)
    text = r.stdout + r.stderr
    if "could not compile" in text or "test result" not in text:
        sys.exit("does not build:\n" + text[-3000:])
    return dict(re.findall(r"^test (?:\w+::)*(\w+)(?: - should panic)? \.\.\. (ok|FAILED)", text, re.M))


# copyfile gives the copies a new date. With the old one cargo would keep the last fault of an earlier run in its build.
for folder in ("src", "tests", "examples", "benches", "docs"):
    shutil.copytree(HERE / folder, COPY / folder, dirs_exist_ok=True, copy_function=shutil.copyfile)
for name in ("Cargo.toml", "Cargo.lock", "README.md"):
    shutil.copyfile(HERE / name, COPY / name)
clean = run()
if set(clean.values()) != {"ok"}:
    sys.exit(f"a test fails without a fault: {clean}")
seen, missed = set(), 0
chosen = [fault for fault in FAULTS if not options.files or fault[0] in options.files][part - 1 :: parts]
for file, old, new, expected in chosen:
    text = (HERE / "src" / file).read_text(encoding="utf-8")
    if old not in text:
        sys.exit(f"{file} has no longer the text: {old}")
    (COPY / "src" / file).write_text(text.replace(old, new, 1), encoding="utf-8")
    result = run()
    # A fault can also end the whole program; the tests that did not come to their end count as failed.
    failed = {test for test in clean if result.get(test) != "ok"}
    (COPY / "src" / file).write_text(text, encoding="utf-8")
    not_seen = set(expected) - failed
    missed += len(not_seen)
    seen |= failed
    print(f"{'NOT SEEN by ' + ', '.join(sorted(not_seen)) if not_seen else 'found'}: {file}: {old.strip()[:70]} ({len(failed)} tests failed)", flush=True)
if options.seen:
    note = {"part": part, "of": parts, "run": len(chosen), "missed": missed, "seen": sorted(seen), "tests": sorted(clean)}
    pathlib.Path(options.seen).write_text(json.dumps(note), encoding="utf-8")
# Only a run of all faults can say that no fault makes a test fail.
never = [] if options.files or parts > 1 else sorted(set(clean) - seen)
print(f"{len(chosen)} faults; tests that no fault made fail: {', '.join(never) or ('not judged here' if options.files or parts > 1 else 'none')}")
sys.exit(bool(missed or never))
