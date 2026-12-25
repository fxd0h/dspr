# SPDX-License-Identifier: GPL-3.0-only
# Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

"""Shows that the tests can fail: puts one fault at a time into a copy of the library and expects the named tests to fail.
The sources are not changed; the copy lies in the target folder. A test that no fault makes fail is reported too."""
import os
import pathlib
import re
import shutil
import subprocess
import sys

HERE = pathlib.Path(__file__).resolve().parent.parent
TARGET = pathlib.Path(os.environ.get("CARGO_TARGET_DIR", HERE / "target"))
COPY = TARGET / "faults" / "copy"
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
    ("effect.rs", "let mut part = [[0.0; N]; PART];", "let mut part = vec![[0.0; N]; PART];", ["processing_does_not_allocate"]),
]


def run():
    env = dict(os.environ, CARGO_TARGET_DIR=str(TARGET / "faults" / "target"))
    r = subprocess.run([os.environ.get("CARGO", "cargo"), "test", "--no-fail-fast", "--lib", "--tests"], cwd=COPY, env=env, capture_output=True, text=True)
    text = r.stdout + r.stderr
    if "could not compile" in text or "test result" not in text:
        sys.exit("does not build:\n" + text[-3000:])
    return dict(re.findall(r"^test (?:\w+::)*(\w+) \.\.\. (ok|FAILED)", text, re.M))


# copyfile gives the copies a new date. With the old one cargo would keep the last fault of an earlier run in its build.
for part in ("src", "tests", "examples", "docs"):
    shutil.copytree(HERE / part, COPY / part, dirs_exist_ok=True, copy_function=shutil.copyfile)
for name in ("Cargo.toml", "Cargo.lock", "README.md"):
    shutil.copyfile(HERE / name, COPY / name)
clean = run()
if set(clean.values()) != {"ok"}:
    sys.exit(f"a test fails without a fault: {clean}")
seen, missed = set(), 0
for file, old, new, expected in FAULTS:
    text = (HERE / "src" / file).read_text(encoding="utf-8")
    if old not in text:
        sys.exit(f"{file} has no longer the text: {old}")
    (COPY / "src" / file).write_text(text.replace(old, new, 1), encoding="utf-8")
    failed = {test for test, result in run().items() if result == "FAILED"}
    (COPY / "src" / file).write_text(text, encoding="utf-8")
    not_seen = set(expected) - failed
    missed += len(not_seen)
    seen |= failed
    print(f"{'NOT SEEN by ' + ', '.join(sorted(not_seen)) if not_seen else 'found'}: {file}: {old.strip()[:70]} ({len(failed)} tests failed)")
never = sorted(set(clean) - seen)
print(f"{len(FAULTS)} faults; tests that no fault made fail: {', '.join(never) or 'none'}")
sys.exit(bool(missed or never))
