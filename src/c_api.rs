// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! The C interface of `include/dspr.h`, with the feature `c-api`.
//!
//! No function here panics on a wrong voice, a wrong number of voices or a null pointer: they give null, false or nothing.
#![allow(non_camel_case_types, clippy::missing_safety_doc)]

use crate::design::{self, Coefficients, OnePoleCoefficients, SvfCoefficients};
use crate::*;
use core::slice::{from_raw_parts, from_raw_parts_mut};

/// New settings for one voice, for any effect.
enum Setting {
    Biquad(Coefficients),
    OnePole(OnePoleCoefficients),
    Envelope(f64, f64, f64),
    Comb(f32, f32),
    Svf(SvfCoefficients, u32),
    Gain(f32, u32),
    Delay(f32, u32),
    Compressor(f64, CompressorSettings),
    Limiter(f64, f64, f64),
    Link(bool),
}

/// What an effect takes. False for settings of another effect.
trait Takes {
    fn take(&mut self, voice: usize, setting: Setting) -> bool;
    fn late(&self) -> usize {
        0
    }
}

macro_rules! takes {
    ($effect:ident, |$e:ident, $voice:ident| $($pattern:pat => $set:expr),+ $(; $late:expr)?) => {
        impl<const N: usize> Takes for $effect<N>
        where
            Voices: Width<N>,
        {
            fn take(&mut self, $voice: usize, setting: Setting) -> bool {
                let $e = self;
                match setting {
                    $($pattern => $set,)+
                    _ => return false,
                }
                true
            }
            $(fn late(&self) -> usize { ($late)(self) })?
        }
    };
}
takes!(Biquad, |e, voice| Setting::Biquad(c) => e.set(voice, c));
takes!(OnePole, |e, voice| Setting::OnePole(c) => e.set(voice, c));
takes!(Envelope, |e, voice| Setting::Envelope(rate, attack, release) => e.set(voice, rate, attack, release));
takes!(Comb, |e, voice| Setting::Comb(delay, feedback) => e.set(voice, delay, feedback));
takes!(Svf, |e, voice| Setting::Svf(c, samples) => e.move_to(voice, c, samples));
takes!(Gain, |e, voice| Setting::Gain(gain, samples) => e.move_to(voice, gain, samples));
takes!(Delay, |e, voice| Setting::Delay(delay, samples) => e.move_to(voice, delay, samples));
takes!(Compressor, |e, voice| Setting::Compressor(rate, s) => e.set(voice, rate, s), Setting::Link(linked) => e.link(linked));
takes!(Limiter, |e, voice| Setting::Limiter(rate, ceiling, release) => e.set(voice, rate, ceiling, release), Setting::Link(linked) => e.link(linked);
    |e: &Limiter<N>| e.latency());

/// An effect with any number of voices.
trait Handle {
    fn voices(&self) -> usize;
    fn late(&self) -> usize;
    fn set(&mut self, voice: usize, setting: Setting) -> bool;
    fn reset(&mut self);
    unsafe fn process(&mut self, frames: *mut f32, count: usize, plain: bool);
    unsafe fn process_planar(&mut self, voices: *const *mut f32, count: usize);
}

struct Of<E, const N: usize>(E);

impl<E: Effect<N> + Takes, const N: usize> Handle for Of<E, N> {
    fn voices(&self) -> usize {
        N
    }
    fn late(&self) -> usize {
        self.0.late()
    }
    fn set(&mut self, voice: usize, setting: Setting) -> bool {
        voice < N && self.0.take(voice, setting)
    }
    fn reset(&mut self) {
        self.0.reset();
    }
    unsafe fn process(&mut self, frames: *mut f32, count: usize, plain: bool) {
        // SAFETY: the caller promises `count` frames of N samples there.
        let block = unsafe { from_raw_parts_mut(frames.cast::<[f32; N]>(), count) };
        if plain {
            self.0.process_plain(block);
        } else {
            self.0.process(block);
        }
    }
    unsafe fn process_planar(&mut self, voices: *const *mut f32, count: usize) {
        // SAFETY: the caller promises N pointers to `count` samples each, no two buffers with a common part.
        unsafe {
            let voices = from_raw_parts(voices, N);
            if voices.iter().all(|voice| !voice.is_null()) {
                self.0.process_planar(core::array::from_fn(|v| from_raw_parts_mut(voices[v], count)));
            }
        }
    }
}

/// An effect. Made by one of the `_new` functions, ended by [`dspr_free`].
pub struct dspr_effect(Box<dyn Handle>);

macro_rules! new {
    ($voices:expr, $effect:ident, $($arg:expr),*) => {{
        let handle: Box<dyn Handle> = match $voices {
            1 => Box::new(Of::<_, 1>($effect::<1>::new($($arg),*))),
            2 => Box::new(Of::<_, 2>($effect::<2>::new($($arg),*))),
            4 => Box::new(Of::<_, 4>($effect::<4>::new($($arg),*))),
            8 => Box::new(Of::<_, 8>($effect::<8>::new($($arg),*))),
            16 => Box::new(Of::<_, 16>($effect::<16>::new($($arg),*))),
            _ => return core::ptr::null_mut(),
        };
        Box::into_raw(Box::new(dspr_effect(handle)))
    }};
}

/// See [`Biquad::new`].
#[no_mangle]
pub extern "C" fn dspr_biquad_new(voices: usize, settings: Coefficients) -> *mut dspr_effect {
    new!(voices, Biquad, settings)
}
/// See [`OnePole::new`].
#[no_mangle]
pub extern "C" fn dspr_one_pole_new(voices: usize, settings: OnePoleCoefficients) -> *mut dspr_effect {
    new!(voices, OnePole, settings)
}
/// See [`Envelope::new`].
#[no_mangle]
pub extern "C" fn dspr_envelope_new(voices: usize, rate: f64, attack: f64, release: f64) -> *mut dspr_effect {
    new!(voices, Envelope, rate, attack, release)
}
/// See [`Comb::new`].
#[no_mangle]
pub extern "C" fn dspr_comb_new(voices: usize, longest: usize, delay: f32, feedback: f32) -> *mut dspr_effect {
    new!(voices, Comb, longest.min(LONGEST), delay, feedback)
}
/// See [`Svf::new`].
#[no_mangle]
pub extern "C" fn dspr_svf_new(voices: usize, settings: SvfCoefficients) -> *mut dspr_effect {
    new!(voices, Svf, settings)
}
/// See [`Gain::new`].
#[no_mangle]
pub extern "C" fn dspr_gain_new(voices: usize, gain: f32) -> *mut dspr_effect {
    new!(voices, Gain, gain)
}
/// See [`Delay::new`].
#[no_mangle]
pub extern "C" fn dspr_delay_new(voices: usize, longest: usize, delay: f32) -> *mut dspr_effect {
    new!(voices, Delay, longest.min(LONGEST), delay)
}
/// See [`Compressor::new`].
#[no_mangle]
pub extern "C" fn dspr_compressor_new(voices: usize, rate: f64, settings: CompressorSettings) -> *mut dspr_effect {
    new!(voices, Compressor, rate, settings)
}
/// See [`Limiter::new`].
#[no_mangle]
pub extern "C" fn dspr_limiter_new(voices: usize, rate: f64, ceiling: f64, ahead: f64, release: f64) -> *mut dspr_effect {
    new!(voices, Limiter, rate, ceiling, ahead, release)
}

/// Longest delay line that C may ask for: over three minutes at 48 kHz.
const LONGEST: usize = 10_000_000;

unsafe fn set(effect: *mut dspr_effect, voice: usize, setting: Setting) -> bool {
    // SAFETY: null, or an effect that nobody else uses now; the caller promises it.
    unsafe { effect.as_mut() }.is_some_and(|effect| effect.0.set(voice, setting))
}

/// See [`Biquad::set`].
#[no_mangle]
pub unsafe extern "C" fn dspr_biquad_set(effect: *mut dspr_effect, voice: usize, settings: Coefficients) -> bool {
    unsafe { set(effect, voice, Setting::Biquad(settings)) }
}
/// See [`OnePole::set`].
#[no_mangle]
pub unsafe extern "C" fn dspr_one_pole_set(effect: *mut dspr_effect, voice: usize, settings: OnePoleCoefficients) -> bool {
    unsafe { set(effect, voice, Setting::OnePole(settings)) }
}
/// See [`Envelope::set`].
#[no_mangle]
pub unsafe extern "C" fn dspr_envelope_set(effect: *mut dspr_effect, voice: usize, rate: f64, attack: f64, release: f64) -> bool {
    unsafe { set(effect, voice, Setting::Envelope(rate, attack, release)) }
}
/// See [`Comb::set`].
#[no_mangle]
pub unsafe extern "C" fn dspr_comb_set(effect: *mut dspr_effect, voice: usize, delay: f32, feedback: f32) -> bool {
    unsafe { set(effect, voice, Setting::Comb(delay, feedback)) }
}
/// See [`Svf::move_to`].
#[no_mangle]
pub unsafe extern "C" fn dspr_svf_move_to(effect: *mut dspr_effect, voice: usize, settings: SvfCoefficients, samples: u32) -> bool {
    unsafe { set(effect, voice, Setting::Svf(settings, samples)) }
}
/// See [`Gain::move_to`].
#[no_mangle]
pub unsafe extern "C" fn dspr_gain_move_to(effect: *mut dspr_effect, voice: usize, gain: f32, samples: u32) -> bool {
    unsafe { set(effect, voice, Setting::Gain(gain, samples)) }
}
/// See [`Delay::move_to`].
#[no_mangle]
pub unsafe extern "C" fn dspr_delay_move_to(effect: *mut dspr_effect, voice: usize, delay: f32, samples: u32) -> bool {
    unsafe { set(effect, voice, Setting::Delay(delay, samples)) }
}
/// See [`Compressor::set`].
#[no_mangle]
pub unsafe extern "C" fn dspr_compressor_set(effect: *mut dspr_effect, voice: usize, rate: f64, settings: CompressorSettings) -> bool {
    unsafe { set(effect, voice, Setting::Compressor(rate, settings)) }
}
/// See [`Limiter::set`].
#[no_mangle]
pub unsafe extern "C" fn dspr_limiter_set(effect: *mut dspr_effect, voice: usize, rate: f64, ceiling: f64, release: f64) -> bool {
    unsafe { set(effect, voice, Setting::Limiter(rate, ceiling, release)) }
}
/// See [`Compressor::link`] and [`Limiter::link`].
#[no_mangle]
pub unsafe extern "C" fn dspr_link(effect: *mut dspr_effect, linked: bool) -> bool {
    unsafe { set(effect, 0, Setting::Link(linked)) }
}

/// See [`Effect::process`].
#[no_mangle]
pub unsafe extern "C" fn dspr_process(effect: *mut dspr_effect, frames: *mut f32, count: usize) {
    if let (Some(effect), false) = (unsafe { effect.as_mut() }, frames.is_null()) {
        unsafe { effect.0.process(frames, count, false) }
    }
}
/// See [`Effect::process_plain`].
#[no_mangle]
pub unsafe extern "C" fn dspr_process_plain(effect: *mut dspr_effect, frames: *mut f32, count: usize) {
    if let (Some(effect), false) = (unsafe { effect.as_mut() }, frames.is_null()) {
        unsafe { effect.0.process(frames, count, true) }
    }
}
/// See [`Effect::process_planar`].
#[no_mangle]
pub unsafe extern "C" fn dspr_process_planar(effect: *mut dspr_effect, voices: *const *mut f32, count: usize) {
    if let (Some(effect), false) = (unsafe { effect.as_mut() }, voices.is_null()) {
        unsafe { effect.0.process_planar(voices, count) }
    }
}
/// See [`Effect::reset`].
#[no_mangle]
pub unsafe extern "C" fn dspr_reset(effect: *mut dspr_effect) {
    if let Some(effect) = unsafe { effect.as_mut() } {
        effect.0.reset();
    }
}
/// The number of voices; 0 for null.
#[no_mangle]
pub unsafe extern "C" fn dspr_voices(effect: *const dspr_effect) -> usize {
    unsafe { effect.as_ref() }.map_or(0, |effect| effect.0.voices())
}
/// How many samples the output is late: [`Limiter::latency`], 0 for the other effects.
#[no_mangle]
pub unsafe extern "C" fn dspr_latency(effect: *const dspr_effect) -> usize {
    unsafe { effect.as_ref() }.map_or(0, |effect| effect.0.late())
}
/// Ends an effect and gives its memory back. Null is allowed.
#[no_mangle]
pub unsafe extern "C" fn dspr_free(effect: *mut dspr_effect) {
    if !effect.is_null() {
        drop(unsafe { Box::from_raw(effect) });
    }
}

macro_rules! designs {
    ($($name:ident $settings:ident, $make:expr, ($($arg:ident),*);)*) => {$(
        /// See the function of the same name in [`design`].
        #[no_mangle]
        pub extern "C" fn $name($($arg: f64),*) -> $settings {
            $make($($arg),*)
        }
    )*};
}
designs! {
    dspr_low_pass Coefficients, design::low_pass, (rate, freq, q);
    dspr_high_pass Coefficients, design::high_pass, (rate, freq, q);
    dspr_band_pass Coefficients, design::band_pass, (rate, freq, q);
    dspr_notch Coefficients, design::notch, (rate, freq, q);
    dspr_all_pass Coefficients, design::all_pass, (rate, freq, q);
    dspr_peak Coefficients, design::peak, (rate, freq, q, gain);
    dspr_low_shelf Coefficients, design::low_shelf, (rate, freq, q, gain);
    dspr_high_shelf Coefficients, design::high_shelf, (rate, freq, q, gain);
    dspr_one_pole_low_pass OnePoleCoefficients, design::one_pole_low_pass, (rate, freq);
    dspr_svf_low_pass SvfCoefficients, SvfCoefficients::low_pass, (rate, freq, q);
    dspr_svf_high_pass SvfCoefficients, SvfCoefficients::high_pass, (rate, freq, q);
    dspr_svf_band_pass SvfCoefficients, SvfCoefficients::band_pass, (rate, freq, q);
    dspr_svf_notch SvfCoefficients, SvfCoefficients::notch, (rate, freq, q);
    dspr_svf_peak SvfCoefficients, SvfCoefficients::peak, (rate, freq, q, gain);
    dspr_svf_low_shelf SvfCoefficients, SvfCoefficients::low_shelf, (rate, freq, q, gain);
    dspr_svf_high_shelf SvfCoefficients, SvfCoefficients::high_shelf, (rate, freq, q, gain);
}

/// See [`Coefficients::response`].
#[no_mangle]
pub extern "C" fn dspr_response(settings: Coefficients, rate: f64, freq: f64) -> f64 {
    settings.response(rate, freq)
}

/// See [`Curve::new`]; null if the points make no curve. `controls` holds one point fewer than `points` and may be null for straight lines.
#[no_mangle]
pub unsafe extern "C" fn dspr_curve_new(points: *const [f32; 2], count: usize, controls: *const [f32; 2]) -> *mut Curve {
    if points.is_null() || count == 0 {
        return core::ptr::null_mut();
    }
    let points = unsafe { from_raw_parts(points, count) };
    let curve = if controls.is_null() { Curve::lines(points) } else { Curve::new(points, unsafe { from_raw_parts(controls, count - 1) }) };
    curve.map_or(core::ptr::null_mut(), |curve| Box::into_raw(Box::new(curve)))
}
/// See [`Curve::read`].
#[no_mangle]
pub unsafe extern "C" fn dspr_curve_read(curve: *const Curve, block: *mut f32, count: usize) {
    if let (Some(curve), false) = (unsafe { curve.as_ref() }, block.is_null()) {
        curve.read(unsafe { from_raw_parts_mut(block, count) });
    }
}
/// Ends a curve. Null is allowed.
#[no_mangle]
pub unsafe extern "C" fn dspr_curve_free(curve: *mut Curve) {
    if !curve.is_null() {
        drop(unsafe { Box::from_raw(curve) });
    }
}

/// See [`pan`]; writes the gains for left and right to `gains`.
#[no_mangle]
pub unsafe extern "C" fn dspr_pan(place: f64, gains: *mut [f32; 2]) {
    if let Some(gains) = unsafe { gains.as_mut() } {
        *gains = pan(place);
    }
}

/// A mixer with any number of voices.
#[allow(clippy::large_enum_variant)]
pub enum dspr_mixer {
    #[doc(hidden)]
    M1(Mixer<1>),
    #[doc(hidden)]
    M2(Mixer<2>),
    #[doc(hidden)]
    M4(Mixer<4>),
    #[doc(hidden)]
    M8(Mixer<8>),
    #[doc(hidden)]
    M16(Mixer<16>),
}

/// See [`Mixer::new`].
#[no_mangle]
pub extern "C" fn dspr_mixer_new(voices: usize, left: f32, right: f32) -> *mut dspr_mixer {
    Box::into_raw(Box::new(match voices {
        1 => dspr_mixer::M1(Mixer::new([left, right])),
        2 => dspr_mixer::M2(Mixer::new([left, right])),
        4 => dspr_mixer::M4(Mixer::new([left, right])),
        8 => dspr_mixer::M8(Mixer::new([left, right])),
        16 => dspr_mixer::M16(Mixer::new([left, right])),
        _ => return core::ptr::null_mut(),
    }))
}
/// See [`Mixer::move_to`].
#[no_mangle]
pub unsafe extern "C" fn dspr_mixer_move_to(mixer: *mut dspr_mixer, voice: usize, left: f32, right: f32, samples: u32) -> bool {
    fn go<const N: usize>(mixer: &mut Mixer<N>, voice: usize, gains: [f32; 2], samples: u32) -> bool
    where
        Voices: Width<N>,
    {
        if voice < N {
            mixer.move_to(voice, gains, samples);
        }
        voice < N
    }
    let gains = [left, right];
    match unsafe { mixer.as_mut() } {
        None => false,
        Some(dspr_mixer::M1(m)) => go(m, voice, gains, samples),
        Some(dspr_mixer::M2(m)) => go(m, voice, gains, samples),
        Some(dspr_mixer::M4(m)) => go(m, voice, gains, samples),
        Some(dspr_mixer::M8(m)) => go(m, voice, gains, samples),
        Some(dspr_mixer::M16(m)) => go(m, voice, gains, samples),
    }
}
/// See [`Mixer::add`]. `frames` and `stereo` must not have a common part.
#[no_mangle]
pub unsafe extern "C" fn dspr_mixer_add(mixer: *mut dspr_mixer, frames: *const f32, stereo: *mut f32, count: usize) {
    unsafe fn go<const N: usize>(mixer: &mut Mixer<N>, frames: *const f32, stereo: *mut f32, count: usize)
    where
        Voices: Width<N>,
    {
        // SAFETY: the caller promises `count` frames at both places.
        unsafe { mixer.add(from_raw_parts(frames.cast(), count), from_raw_parts_mut(stereo.cast(), count)) }
    }
    if frames.is_null() || stereo.is_null() {
        return;
    }
    unsafe {
        match mixer.as_mut() {
            None => {}
            Some(dspr_mixer::M1(m)) => go(m, frames, stereo, count),
            Some(dspr_mixer::M2(m)) => go(m, frames, stereo, count),
            Some(dspr_mixer::M4(m)) => go(m, frames, stereo, count),
            Some(dspr_mixer::M8(m)) => go(m, frames, stereo, count),
            Some(dspr_mixer::M16(m)) => go(m, frames, stereo, count),
        }
    }
}
/// Ends a mixer. Null is allowed.
#[no_mangle]
pub unsafe extern "C" fn dspr_mixer_free(mixer: *mut dspr_mixer) {
    if !mixer.is_null() {
        drop(unsafe { Box::from_raw(mixer) });
    }
}
