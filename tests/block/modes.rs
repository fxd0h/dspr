// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! Floating-point modes of the thread, and a way to run something in one.

use core::arch::asm;

pub const TO_ZERO: u64 = 1 << 24;
pub const ALTERNATE: u64 = 1 << 1;
/// Single values keep the upper lanes of their register.
const UPPER_LANES: u64 = 1 << 2;
pub const INPUTS_TO_ZERO: u64 = 1;
const UP: u64 = 1 << 22;
const DOWN: u64 = 2 << 22;
const CHOP: u64 = 3 << 22;
/// These need the extension FEAT_AFP. All others are on every ARM64 processor.
const EXTENSION: u64 = ALTERNATE | UPPER_LANES | INPUTS_TO_ZERO;

pub const MODES: [Mode; 13] = [
    Mode { name: "default", bits: 0 },
    Mode { name: "flush to zero", bits: TO_ZERO },
    Mode { name: "round to zero", bits: CHOP },
    Mode { name: "round up", bits: UP },
    Mode { name: "round down", bits: DOWN },
    Mode { name: "flush and round to zero", bits: TO_ZERO | CHOP },
    Mode { name: "alternate NaN", bits: ALTERNATE },
    Mode { name: "alternate NaN, round to zero", bits: ALTERNATE | CHOP },
    Mode { name: "all alternate, flush", bits: EXTENSION & !INPUTS_TO_ZERO | TO_ZERO },
    Mode { name: "all alternate, flush, round to zero", bits: EXTENSION & !INPUTS_TO_ZERO | TO_ZERO | CHOP },
    Mode { name: "all alternate, flush, inputs too", bits: EXTENSION | TO_ZERO },
    Mode { name: "all alternate, flush, inputs too, round to zero", bits: EXTENSION | TO_ZERO | CHOP },
    Mode { name: "all alternate, flush, round down", bits: EXTENSION & !INPUTS_TO_ZERO | TO_ZERO | DOWN },
];

#[derive(Clone, Copy, Debug)]
pub struct Mode {
    pub name: &'static str,
    pub bits: u64,
}

fn read() -> u64 {
    let mode;
    // SAFETY: reads the control register of the thread.
    unsafe { asm!("mrs {}, fpcr", out(reg) mode) };
    mode
}

fn write(mode: u64) {
    // SAFETY: only `Mode::run` uses this, and it puts the old mode back.
    unsafe { asm!("msr fpcr, {}", "isb", in(reg) mode) };
}

/// The compiler may move arithmetic over the change of the mode unless it cannot see what is called.
#[inline(never)]
fn call<T>(f: impl FnOnce() -> T) -> T {
    std::hint::black_box(std::hint::black_box(f)())
}

impl Mode {
    fn exists(self) -> bool {
        let old = read();
        write(self.bits);
        let got = read();
        write(old);
        assert!(got == self.bits || self.bits & EXTENSION != 0, "no mode {}", self.name);
        got == self.bits
    }

    pub fn run<T>(self, f: impl FnOnce() -> T) -> T {
        let old = read();
        write(self.bits);
        let before = read();
        let result = (before == self.bits).then(|| call(f));
        let after = read();
        write(old);
        assert_eq!(before, self.bits, "this processor does not have the mode {}", self.name);
        assert_eq!(after, self.bits, "the function changed the floating-point mode");
        result.unwrap()
    }
}

/// Every mode of this processor. A line names each one that it does not have.
pub fn each_mode(what: &str, mut f: impl FnMut(Mode)) {
    for mode in MODES {
        if mode.exists() {
            f(mode);
        } else {
            println!("{what}: LEFT OUT, this processor does not have the mode {}", mode.name);
        }
    }
}
