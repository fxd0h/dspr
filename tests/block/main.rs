// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! The module `block`: its forms against each other, against exact arithmetic and against its meaning, in many floating-point modes.
#![cfg(all(feature = "block", target_arch = "aarch64"))]

#[path = "../common/mod.rs"]
mod common;
mod exact;
mod meaning;
mod model;
mod modes;
mod same_bits;
mod values;
mod written;
