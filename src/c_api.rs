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
    AllPass(usize, f32),
    Reverb(ReverbSettings, u32),
    Link(bool),
}

/// What an effect takes. False for settings of another effect.
trait Takes {
    fn restart(&mut self, voice: usize);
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
            fn restart(&mut self, voice: usize) {
                self.reset_voice(voice);
            }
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
takes!(AllPass, |e, voice| Setting::AllPass(delay, gain) => e.set(voice, delay, gain));
takes!(Reverb, |e, voice| Setting::Reverb(s, samples) => e.move_to(voice, s, samples));
takes!(Compressor, |e, voice| Setting::Compressor(rate, s) => e.set(voice, rate, s), Setting::Link(linked) => e.link(linked));
takes!(Limiter, |e, voice| Setting::Limiter(rate, ceiling, release) => e.set(voice, rate, ceiling, release), Setting::Link(linked) => e.link(linked);
    |e: &Limiter<N>| e.latency());

/// An effect with any number of voices.
trait Handle {
    fn voices(&self) -> usize;
    fn late(&self) -> usize;
    fn set(&mut self, voice: usize, setting: Setting) -> bool;
    fn reset(&mut self);
    fn reset_voice(&mut self, voice: usize) -> bool;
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
    fn reset_voice(&mut self, voice: usize) -> bool {
        if voice < N {
            self.0.restart(voice);
        }
        voice < N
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

/// See [`AllPass::new`].
#[no_mangle]
pub extern "C" fn dspr_all_pass_new(voices: usize, longest: usize, delay: usize, gain: f32) -> *mut dspr_effect {
    new!(voices, AllPass, longest.min(LONGEST), delay, gain)
}
/// See [`Reverb::new`].
#[no_mangle]
pub extern "C" fn dspr_reverb_new(voices: usize, rate: f64, size: f64, before: f64, settings: ReverbSettings) -> *mut dspr_effect {
    new!(voices, Reverb, rate, size, before, settings)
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
/// See [`AllPass::set`].
#[no_mangle]
pub unsafe extern "C" fn dspr_all_pass_set(effect: *mut dspr_effect, voice: usize, delay: usize, gain: f32) -> bool {
    unsafe { set(effect, voice, Setting::AllPass(delay, gain)) }
}
/// See [`Reverb::move_to`].
#[no_mangle]
pub unsafe extern "C" fn dspr_reverb_move_to(effect: *mut dspr_effect, voice: usize, settings: ReverbSettings, samples: u32) -> bool {
    unsafe { set(effect, voice, Setting::Reverb(settings, samples)) }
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
/// Makes one voice as new; the others keep their bits. See `reset_voice` of the effect's type. False for a voice that is not there, and for null.
#[no_mangle]
pub unsafe extern "C" fn dspr_reset_voice(effect: *mut dspr_effect, voice: usize) -> bool {
    unsafe { effect.as_mut() }.is_some_and(|effect| effect.0.reset_voice(voice))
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
/// See [`Matrix::reset_voice`].
#[no_mangle]
pub unsafe extern "C" fn dspr_mixer_reset_voice(mixer: *mut dspr_mixer, voice: usize) -> bool {
    fn go<const N: usize>(mixer: &mut Mixer<N>, voice: usize) -> bool {
        if voice < N {
            mixer.reset_voice(voice);
        }
        voice < N
    }
    match unsafe { mixer.as_mut() } {
        None => false,
        Some(dspr_mixer::M1(m)) => go(m, voice),
        Some(dspr_mixer::M2(m)) => go(m, voice),
        Some(dspr_mixer::M4(m)) => go(m, voice),
        Some(dspr_mixer::M8(m)) => go(m, voice),
        Some(dspr_mixer::M16(m)) => go(m, voice),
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

/// A box with one of the five numbers of voices in it, or null for any other number.
macro_rules! boxed {
    ($voices:expr, $object:ty, $wrap:ident, |$n:ident| $make:expr) => {{
        macro_rules! with {
            ($number:literal) => {{
                const $n: usize = $number;
                Box::new($make) as Box<$object>
            }};
        }
        let object = match $voices {
            1 => with!(1),
            2 => with!(2),
            4 => with!(4),
            8 => with!(8),
            16 => with!(16),
            _ => return core::ptr::null_mut(),
        };
        Box::into_raw(Box::new($wrap(object)))
    }};
}

trait Bus {
    fn reset_voice(&mut self, voice: usize) -> bool;
    unsafe fn move_to(&mut self, voice: usize, gains: *const f32, samples: u32) -> bool;
    unsafe fn add(&mut self, frames: *const f32, sum: *mut f32, count: usize);
}

impl<const N: usize, const M: usize> Bus for Matrix<N, M>
where
    Voices: Width<N>,
{
    fn reset_voice(&mut self, voice: usize) -> bool {
        if voice < N {
            Matrix::reset_voice(self, voice);
        }
        voice < N
    }
    unsafe fn move_to(&mut self, voice: usize, gains: *const f32, samples: u32) -> bool {
        if voice < N {
            // SAFETY: the caller promises M numbers there.
            Matrix::move_to(self, voice, unsafe { gains.cast::<[f32; M]>().read_unaligned() }, samples);
        }
        voice < N
    }
    unsafe fn add(&mut self, frames: *const f32, sum: *mut f32, count: usize) {
        // SAFETY: the caller promises `count` frames at both places.
        unsafe { Matrix::add(self, from_raw_parts(frames.cast(), count), from_raw_parts_mut(sum.cast(), count)) }
    }
}

/// A matrix with any number of voices and 1, 2, 4, 6 or 8 outputs.
pub struct dspr_matrix(Box<dyn Bus>);

/// See [`Matrix::new`]. `gains` holds one number for each output.
#[no_mangle]
pub unsafe extern "C" fn dspr_matrix_new(voices: usize, outputs: usize, gains: *const f32) -> *mut dspr_matrix {
    if gains.is_null() {
        return core::ptr::null_mut();
    }
    macro_rules! with {
        ($m:literal) => {
            // SAFETY: the caller promises so many numbers there.
            boxed!(voices, dyn Bus, dspr_matrix, |N| Matrix::<N, $m>::new(unsafe { gains.cast::<[f32; $m]>().read_unaligned() }))
        };
    }
    match outputs {
        1 => with!(1),
        2 => with!(2),
        4 => with!(4),
        6 => with!(6),
        8 => with!(8),
        _ => core::ptr::null_mut(),
    }
}
/// See [`Matrix::move_to`].
#[no_mangle]
pub unsafe extern "C" fn dspr_matrix_move_to(matrix: *mut dspr_matrix, voice: usize, gains: *const f32, samples: u32) -> bool {
    match unsafe { matrix.as_mut() } {
        Some(matrix) if !gains.is_null() => unsafe { matrix.0.move_to(voice, gains, samples) },
        _ => false,
    }
}
/// See [`Matrix::reset_voice`]. False for a voice that is not there, and for null.
#[no_mangle]
pub unsafe extern "C" fn dspr_matrix_reset_voice(matrix: *mut dspr_matrix, voice: usize) -> bool {
    unsafe { matrix.as_mut() }.is_some_and(|matrix| matrix.0.reset_voice(voice))
}
/// See [`Matrix::add`]. `frames` and `sum` must not have a common part.
#[no_mangle]
pub unsafe extern "C" fn dspr_matrix_add(matrix: *mut dspr_matrix, frames: *const f32, sum: *mut f32, count: usize) {
    if let (Some(matrix), false, false) = (unsafe { matrix.as_mut() }, frames.is_null(), sum.is_null()) {
        unsafe { matrix.0.add(frames, sum, count) }
    }
}
/// Ends a matrix. Null is allowed.
#[no_mangle]
pub unsafe extern "C" fn dspr_matrix_free(matrix: *mut dspr_matrix) {
    if !matrix.is_null() {
        drop(unsafe { Box::from_raw(matrix) });
    }
}

trait Ball {
    fn reset_voice(&mut self, voice: usize) -> bool;
    fn move_to(&mut self, voice: usize, side: f64, gain: f32, samples: u32) -> bool;
    unsafe fn add(&mut self, frames: *const f32, stereo: *mut f32, count: usize);
    fn reset(&mut self);
}

impl<const N: usize> Ball for Head<N>
where
    Voices: Width<N>,
{
    fn reset_voice(&mut self, voice: usize) -> bool {
        if voice < N {
            Head::reset_voice(self, voice);
        }
        voice < N
    }
    fn move_to(&mut self, voice: usize, side: f64, gain: f32, samples: u32) -> bool {
        if voice < N {
            Head::move_to(self, voice, side, gain, samples);
        }
        voice < N
    }
    unsafe fn add(&mut self, frames: *const f32, stereo: *mut f32, count: usize) {
        // SAFETY: the caller promises `count` frames at both places.
        unsafe { Head::add(self, from_raw_parts(frames.cast(), count), from_raw_parts_mut(stereo.cast(), count)) }
    }
    fn reset(&mut self) {
        Head::reset(self);
    }
}

/// A head with any number of voices around it.
pub struct dspr_head(Box<dyn Ball>);

/// See [`Head::new`].
#[no_mangle]
pub extern "C" fn dspr_head_new(voices: usize, rate: f64, radius: f64) -> *mut dspr_head {
    boxed!(voices, dyn Ball, dspr_head, |N| Head::<N>::new(rate, radius))
}
/// See [`Head::move_to`].
#[no_mangle]
pub unsafe extern "C" fn dspr_head_move_to(head: *mut dspr_head, voice: usize, side: f64, gain: f32, samples: u32) -> bool {
    unsafe { head.as_mut() }.is_some_and(|head| head.0.move_to(voice, side, gain, samples))
}
/// See [`Head::add`]. `frames` and `stereo` must not have a common part.
#[no_mangle]
pub unsafe extern "C" fn dspr_head_add(head: *mut dspr_head, frames: *const f32, stereo: *mut f32, count: usize) {
    if let (Some(head), false, false) = (unsafe { head.as_mut() }, frames.is_null(), stereo.is_null()) {
        unsafe { head.0.add(frames, stereo, count) }
    }
}
/// See [`Head::reset`].
#[no_mangle]
pub unsafe extern "C" fn dspr_head_reset(head: *mut dspr_head) {
    if let Some(head) = unsafe { head.as_mut() } {
        head.0.reset();
    }
}
/// See [`Head::reset_voice`]. False for a voice that is not there, and for null.
#[no_mangle]
pub unsafe extern "C" fn dspr_head_reset_voice(head: *mut dspr_head, voice: usize) -> bool {
    unsafe { head.as_mut() }.is_some_and(|head| head.0.reset_voice(voice))
}
/// Ends a head. Null is allowed.
#[no_mangle]
pub unsafe extern "C" fn dspr_head_free(head: *mut dspr_head) {
    if !head.is_null() {
        drop(unsafe { Box::from_raw(head) });
    }
}

/// A sound for [`dspr_resampler_process`]: see [`Looped`].
#[repr(C)]
#[derive(Clone, Copy)]
pub struct dspr_sound {
    /// Null counts as an empty sound.
    pub samples: *const f32,
    /// How many there are.
    pub length: usize,
    /// First sample of the loop.
    pub loop_start: usize,
    /// The sample behind its last one; 0 for no loop.
    pub loop_end: usize,
}

trait Plays {
    fn sharing(&self, voices: usize, speed: f64) -> *mut dspr_resampler;
    fn reset_voice(&mut self, voice: usize) -> bool;
    fn move_to(&mut self, voice: usize, speed: f64, samples: u32) -> bool;
    fn needs(&self, voice: usize, outputs: usize) -> usize;
    fn ahead(&self) -> usize;
    unsafe fn process(&mut self, sounds: *const dspr_sound, at: *mut usize, frames: *mut f32, count: usize);
    fn reset(&mut self);
}

impl<const N: usize> Plays for Resampler<N>
where
    Voices: Width<N>,
{
    fn sharing(&self, voices: usize, speed: f64) -> *mut dspr_resampler {
        boxed!(voices, dyn Plays, dspr_resampler, |M| Resampler::<N>::sharing::<M>(self, speed))
    }
    fn reset_voice(&mut self, voice: usize) -> bool {
        if voice < N {
            Resampler::reset_voice(self, voice);
        }
        voice < N
    }
    fn move_to(&mut self, voice: usize, speed: f64, samples: u32) -> bool {
        if voice < N {
            Resampler::move_to(self, voice, speed, samples);
        }
        voice < N
    }
    fn needs(&self, voice: usize, outputs: usize) -> usize {
        if voice < N {
            Resampler::needs(self, voice, outputs)
        } else {
            0
        }
    }
    fn ahead(&self) -> usize {
        Resampler::ahead(self)
    }
    unsafe fn process(&mut self, sounds: *const dspr_sound, at: *mut usize, frames: *mut f32, count: usize) {
        // SAFETY: the caller promises N sounds, N places and `count` frames of N samples, no two of them with a common part.
        unsafe {
            let sounds = from_raw_parts(sounds, N);
            let sounds = core::array::from_fn(|v| {
                let dspr_sound { samples, length, loop_start: start, loop_end: end } = sounds[v];
                Looped { sound: if samples.is_null() { &[] } else { from_raw_parts(samples, length) }, start, end }
            });
            self.process_loops(&sounds, &mut *at.cast::<[usize; N]>(), from_raw_parts_mut(frames.cast(), count));
        }
    }
    fn reset(&mut self) {
        Resampler::reset(self);
    }
}

/// A resampler with any number of voices.
pub struct dspr_resampler(Box<dyn Plays>);

/// See [`Resampler::new`]. `quality` counts from 0 for `Linear` to 4 for `Fine`; null for any other number.
#[no_mangle]
pub extern "C" fn dspr_resampler_new(voices: usize, quality: u32, speed: f64) -> *mut dspr_resampler {
    let all = [Quality::Linear, Quality::Cubic, Quality::Quick, Quality::Good, Quality::Fine];
    let Some(quality) = all.get(quality as usize).copied() else { return core::ptr::null_mut() };
    boxed!(voices, dyn Plays, dspr_resampler, |N| Resampler::<N>::new(quality, speed))
}
/// See [`Resampler::following`]. `quality` as in [`dspr_resampler_new`].
#[no_mangle]
pub extern "C" fn dspr_resampler_new_following(voices: usize, quality: u32, speed: f64, highest: f64) -> *mut dspr_resampler {
    let all = [Quality::Linear, Quality::Cubic, Quality::Quick, Quality::Good, Quality::Fine];
    let Some(quality) = all.get(quality as usize).copied() else { return core::ptr::null_mut() };
    boxed!(voices, dyn Plays, dspr_resampler, |N| Resampler::<N>::following(quality, speed, highest))
}
/// See [`Resampler::sharing`]: a new one, for any number of voices, with the tables of this one. Each is freed on its own.
#[no_mangle]
pub unsafe extern "C" fn dspr_resampler_sharing(resampler: *const dspr_resampler, voices: usize, speed: f64) -> *mut dspr_resampler {
    unsafe { resampler.as_ref() }.map_or(core::ptr::null_mut(), |resampler| resampler.0.sharing(voices, speed))
}
/// See [`Resampler::move_to`].
#[no_mangle]
pub unsafe extern "C" fn dspr_resampler_move_to(resampler: *mut dspr_resampler, voice: usize, speed: f64, samples: u32) -> bool {
    unsafe { resampler.as_mut() }.is_some_and(|resampler| resampler.0.move_to(voice, speed, samples))
}
/// See [`Resampler::needs`]; 0 for a voice that is not there.
#[no_mangle]
pub unsafe extern "C" fn dspr_resampler_needs(resampler: *const dspr_resampler, voice: usize, outputs: usize) -> usize {
    unsafe { resampler.as_ref() }.map_or(0, |resampler| resampler.0.needs(voice, outputs))
}
/// See [`Resampler::ahead`].
#[no_mangle]
pub unsafe extern "C" fn dspr_resampler_ahead(resampler: *const dspr_resampler) -> usize {
    unsafe { resampler.as_ref() }.map_or(0, |resampler| resampler.0.ahead())
}
/// See [`Resampler::process_loops`]. `sounds` and `at` hold one entry for each voice.
#[no_mangle]
pub unsafe extern "C" fn dspr_resampler_process(resampler: *mut dspr_resampler, sounds: *const dspr_sound, at: *mut usize, frames: *mut f32, count: usize) {
    if let (Some(resampler), false) = (unsafe { resampler.as_mut() }, sounds.is_null() || at.is_null() || frames.is_null()) {
        unsafe { resampler.0.process(sounds, at, frames, count) }
    }
}
/// See [`Resampler::reset`].
#[no_mangle]
pub unsafe extern "C" fn dspr_resampler_reset(resampler: *mut dspr_resampler) {
    if let Some(resampler) = unsafe { resampler.as_mut() } {
        resampler.0.reset();
    }
}
/// See [`Resampler::reset_voice`]. False for a voice that is not there, and for null.
#[no_mangle]
pub unsafe extern "C" fn dspr_resampler_reset_voice(resampler: *mut dspr_resampler, voice: usize) -> bool {
    unsafe { resampler.as_mut() }.is_some_and(|resampler| resampler.0.reset_voice(voice))
}
/// Ends a resampler. Null is allowed.
#[no_mangle]
pub unsafe extern "C" fn dspr_resampler_free(resampler: *mut dspr_resampler) {
    if !resampler.is_null() {
        drop(unsafe { Box::from_raw(resampler) });
    }
}

/// A [`Recording`].
pub struct dspr_recording(Recording);

/// See [`Recording::new`]. The samples are copied. Null for 2^28 samples or more; a sound that is null counts as an empty one.
#[no_mangle]
pub unsafe extern "C" fn dspr_recording_new(sound: *const dspr_sound, highest: f64) -> *mut dspr_recording {
    let Some(sound) = (unsafe { sound.as_ref() }) else { return core::ptr::null_mut() };
    if sound.length >= 1 << 28 {
        return core::ptr::null_mut();
    }
    let samples = if sound.samples.is_null() { &[] } else { unsafe { from_raw_parts(sound.samples, sound.length) } };
    Box::into_raw(Box::new(dspr_recording(Recording::new(samples, sound.loop_start, sound.loop_end, highest))))
}
/// Ends a recording that no player reads any more. Null is allowed.
#[no_mangle]
pub unsafe extern "C" fn dspr_recording_free(recording: *mut dspr_recording) {
    if !recording.is_null() {
        drop(unsafe { Box::from_raw(recording) });
    }
}

/// See [`Recording::samples`]: samples in all copies together. 0 for null.
#[no_mangle]
pub unsafe extern "C" fn dspr_recording_samples(recording: *const dspr_recording) -> usize {
    unsafe { recording.as_ref() }.map_or(0, |recording| recording.0.samples())
}
/// See [`Recording::sample_at`]. 0 for null.
#[no_mangle]
pub unsafe extern "C" fn dspr_recording_sample_at(recording: *const dspr_recording, place: u64) -> f64 {
    unsafe { recording.as_ref() }.map_or(0.0, |recording| recording.0.sample_at(place))
}

trait FromMemory {
    fn sharing(&self, voices: usize, speed: f64) -> *mut dspr_player;
    fn move_to(&mut self, voice: usize, speed: f64, samples: u32) -> bool;
    fn go_to(&mut self, voice: usize, sample: usize) -> bool;
    fn reset_voice(&mut self, voice: usize) -> bool;
    fn go_to_place(&mut self, voice: usize, place: u64) -> bool;
    fn place(&self, voice: usize) -> u64;
    fn speed(&self, voice: usize) -> f64;
    fn ended(&self, voice: usize, recording: &Recording) -> bool;
    unsafe fn process(&mut self, recordings: *const *const dspr_recording, frames: *mut f32, count: usize);
}

impl<const N: usize> FromMemory for Player<N>
where
    Voices: Width<N>,
{
    fn sharing(&self, voices: usize, speed: f64) -> *mut dspr_player {
        boxed!(voices, dyn FromMemory, dspr_player, |M| Player::<N>::sharing::<M>(self, speed))
    }
    fn move_to(&mut self, voice: usize, speed: f64, samples: u32) -> bool {
        if voice < N {
            Player::move_to(self, voice, speed, samples);
        }
        voice < N
    }
    fn go_to(&mut self, voice: usize, sample: usize) -> bool {
        if voice < N {
            Player::go_to(self, voice, sample);
        }
        voice < N
    }
    fn reset_voice(&mut self, voice: usize) -> bool {
        if voice < N {
            Player::reset_voice(self, voice);
        }
        voice < N
    }
    fn go_to_place(&mut self, voice: usize, place: u64) -> bool {
        if voice < N {
            Player::go_to_place(self, voice, place);
        }
        voice < N
    }
    fn place(&self, voice: usize) -> u64 {
        if voice < N {
            Player::place(self, voice)
        } else {
            0
        }
    }
    fn speed(&self, voice: usize) -> f64 {
        if voice < N {
            Player::speed(self, voice)
        } else {
            0.0
        }
    }
    fn ended(&self, voice: usize, recording: &Recording) -> bool {
        voice < N && Player::ended(self, voice, recording)
    }
    unsafe fn process(&mut self, recordings: *const *const dspr_recording, frames: *mut f32, count: usize) {
        // SAFETY: the caller promises N recordings, and `count` frames of N samples.
        unsafe {
            let recordings = from_raw_parts(recordings, N);
            if recordings.iter().all(|recording| !recording.is_null()) {
                self.process(&core::array::from_fn(|v| &(*recordings[v]).0), from_raw_parts_mut(frames.cast(), count));
            }
        }
    }
}

/// A [`Player`] with any number of voices.
pub struct dspr_player(Box<dyn FromMemory>);

/// See [`Player::new`]. `quality` as in [`dspr_resampler_new`].
#[no_mangle]
pub extern "C" fn dspr_player_new(voices: usize, quality: u32, speed: f64) -> *mut dspr_player {
    let all = [Quality::Linear, Quality::Cubic, Quality::Quick, Quality::Good, Quality::Fine];
    let Some(quality) = all.get(quality as usize).copied() else { return core::ptr::null_mut() };
    boxed!(voices, dyn FromMemory, dspr_player, |N| Player::<N>::new(quality, speed))
}
/// See [`Player::sharing`].
#[no_mangle]
pub unsafe extern "C" fn dspr_player_sharing(player: *const dspr_player, voices: usize, speed: f64) -> *mut dspr_player {
    unsafe { player.as_ref() }.map_or(core::ptr::null_mut(), |player| player.0.sharing(voices, speed))
}
/// See [`Player::move_to`].
#[no_mangle]
pub unsafe extern "C" fn dspr_player_move_to(player: *mut dspr_player, voice: usize, speed: f64, samples: u32) -> bool {
    unsafe { player.as_mut() }.is_some_and(|player| player.0.move_to(voice, speed, samples))
}
/// See [`Player::go_to`].
#[no_mangle]
pub unsafe extern "C" fn dspr_player_go_to(player: *mut dspr_player, voice: usize, sample: usize) -> bool {
    unsafe { player.as_mut() }.is_some_and(|player| player.0.go_to(voice, sample))
}
/// See [`Player::go_to_place`].
#[no_mangle]
pub unsafe extern "C" fn dspr_player_go_to_place(player: *mut dspr_player, voice: usize, place: u64) -> bool {
    unsafe { player.as_mut() }.is_some_and(|player| player.0.go_to_place(voice, place))
}
/// See [`Player::place`]. 0 for a voice that is not there, and for null.
#[no_mangle]
pub unsafe extern "C" fn dspr_player_place(player: *const dspr_player, voice: usize) -> u64 {
    unsafe { player.as_ref() }.map_or(0, |player| player.0.place(voice))
}
/// See [`Player::speed`]. 0 for a voice that is not there, and for null.
#[no_mangle]
pub unsafe extern "C" fn dspr_player_speed(player: *const dspr_player, voice: usize) -> f64 {
    unsafe { player.as_ref() }.map_or(0.0, |player| player.0.speed(voice))
}
/// See [`Player::reset_voice`]. False for a voice that is not there, and for null.
#[no_mangle]
pub unsafe extern "C" fn dspr_player_reset_voice(player: *mut dspr_player, voice: usize) -> bool {
    unsafe { player.as_mut() }.is_some_and(|player| player.0.reset_voice(voice))
}
/// See [`Player::ended`].
#[no_mangle]
pub unsafe extern "C" fn dspr_player_ended(player: *const dspr_player, voice: usize, recording: *const dspr_recording) -> bool {
    match unsafe { (player.as_ref(), recording.as_ref()) } {
        (Some(player), Some(recording)) => player.0.ended(voice, &recording.0),
        _ => false,
    }
}
/// See [`Player::process`]. `recordings` holds one for each voice; if one of them is null, nothing happens.
#[no_mangle]
pub unsafe extern "C" fn dspr_player_process(player: *mut dspr_player, recordings: *const *const dspr_recording, frames: *mut f32, count: usize) {
    if let (Some(player), false) = (unsafe { player.as_mut() }, recordings.is_null() || frames.is_null()) {
        unsafe { player.0.process(recordings, frames, count) }
    }
}
/// Ends a player. Null is allowed.
#[no_mangle]
pub unsafe extern "C" fn dspr_player_free(player: *mut dspr_player) {
    if !player.is_null() {
        drop(unsafe { Box::from_raw(player) });
    }
}

macro_rules! conversions {
    ($($name:ident $function:ident $from:ty => $to:ty;)*) => {$(
        /// See the function of the same name in [`samples`].
        #[no_mangle]
        pub unsafe extern "C" fn $name(from: *const $from, to: *mut $to, count: usize) {
            if !from.is_null() && !to.is_null() {
                // SAFETY: the caller promises `count` samples at both places, with no common part.
                unsafe { samples::$function(from_raw_parts(from, count), from_raw_parts_mut(to, count)) }
            }
        }
    )*};
}
conversions! {
    dspr_from_i16 from_i16 i16 => f32;
    dspr_to_i16 to_i16 f32 => i16;
    dspr_from_i24 from_i24 [u8; 3] => f32;
    dspr_to_i24 to_i24 f32 => [u8; 3];
    dspr_from_i24_in_32 from_i24_in_32 i32 => f32;
    dspr_to_i24_in_32 to_i24_in_32 f32 => i32;
}

/// See [`space::Distance::gain`]. `fall`: 0 `Inverse`, 1 `Linear`, 2 `Power`; any other number gives 1.
#[no_mangle]
pub extern "C" fn dspr_distance_gain(fall: u32, nearest: f64, farthest: f64, rolloff: f64, distance: f64) -> f64 {
    let all = [space::Fall::Inverse, space::Fall::Linear, space::Fall::Power];
    all.get(fall as usize).map_or(1.0, |fall| space::Distance { fall: *fall, nearest, farthest, rolloff }.gain(distance))
}
/// See [`space::doppler`]; 1 if one of the pointers is null.
#[no_mangle]
pub unsafe extern "C" fn dspr_doppler(
    sound: f64,
    listener: *const [f64; 3],
    its_velocity: *const [f64; 3],
    source: *const [f64; 3],
    velocity: *const [f64; 3],
) -> f64 {
    match unsafe { (listener.as_ref(), its_velocity.as_ref(), source.as_ref(), velocity.as_ref()) } {
        (Some(listener), Some(its_velocity), Some(source), Some(velocity)) => space::doppler(sound, *listener, *its_velocity, *source, *velocity),
        _ => 1.0,
    }
}

trait Hears {
    fn reset_voice(&mut self, voice: usize) -> bool;
    fn move_to(&mut self, voice: usize, toward: [f64; 3], gain: f32, samples: u32) -> bool;
    unsafe fn add(&mut self, frames: *const f32, stereo: *mut f32, count: usize);
    unsafe fn add_to_buses(&mut self, frames: *const f32, buses: *mut f32, count: usize);
    fn reset(&mut self);
}

impl<const N: usize> Hears for Ears<N>
where
    Voices: Width<N>,
{
    fn reset_voice(&mut self, voice: usize) -> bool {
        if voice < N {
            Ears::reset_voice(self, voice);
        }
        voice < N
    }
    fn move_to(&mut self, voice: usize, toward: [f64; 3], gain: f32, samples: u32) -> bool {
        if voice < N {
            Ears::move_to(self, voice, toward, gain, samples);
        }
        voice < N
    }
    unsafe fn add(&mut self, frames: *const f32, stereo: *mut f32, count: usize) {
        // SAFETY: the caller promises `count` frames at both places.
        unsafe { Ears::add(self, from_raw_parts(frames.cast(), count), from_raw_parts_mut(stereo.cast(), count)) }
    }
    unsafe fn add_to_buses(&mut self, frames: *const f32, buses: *mut f32, count: usize) {
        // SAFETY: the caller promises `count` frames at both places.
        unsafe { Ears::add_to_buses(self, from_raw_parts(frames.cast(), count), from_raw_parts_mut(buses.cast(), count)) }
    }
    fn reset(&mut self) {
        Ears::reset(self);
    }
}

/// A measured head with any number of voices around it.
pub struct dspr_ears(Box<dyn Hears>);

/// See [`Ears::new`]. `model`: 0 `Ku100`, 1 `Kemar`; null for any other number.
#[no_mangle]
pub extern "C" fn dspr_ears_new(voices: usize, rate: f64, model: u32) -> *mut dspr_ears {
    let Some(model) = [Model::Ku100, Model::Kemar].get(model as usize).copied() else { return core::ptr::null_mut() };
    boxed!(voices, dyn Hears, dspr_ears, |N| Ears::<N>::new(rate, model))
}
/// See [`Ears::move_to`].
#[no_mangle]
pub unsafe extern "C" fn dspr_ears_move_to(ears: *mut dspr_ears, voice: usize, toward: *const [f64; 3], gain: f32, samples: u32) -> bool {
    match unsafe { (ears.as_mut(), toward.as_ref()) } {
        (Some(ears), Some(toward)) => ears.0.move_to(voice, *toward, gain, samples),
        _ => false,
    }
}
/// See [`Ears::add`]. `frames` and `stereo` must not have a common part.
#[no_mangle]
pub unsafe extern "C" fn dspr_ears_add(ears: *mut dspr_ears, frames: *const f32, stereo: *mut f32, count: usize) {
    if let (Some(ears), false, false) = (unsafe { ears.as_mut() }, frames.is_null(), stereo.is_null()) {
        unsafe { ears.0.add(frames, stereo, count) }
    }
}
/// See [`Ears::add_to_buses`]. `buses` holds 16 numbers for each frame; it and `frames` must not have a common part.
#[no_mangle]
pub unsafe extern "C" fn dspr_ears_add_to_buses(ears: *mut dspr_ears, frames: *const f32, buses: *mut f32, count: usize) {
    if let (Some(ears), false, false) = (unsafe { ears.as_mut() }, frames.is_null(), buses.is_null()) {
        unsafe { ears.0.add_to_buses(frames, buses, count) }
    }
}
/// See [`Ears::reset`].
#[no_mangle]
pub unsafe extern "C" fn dspr_ears_reset(ears: *mut dspr_ears) {
    if let Some(ears) = unsafe { ears.as_mut() } {
        ears.0.reset();
    }
}
/// See [`Ears::reset_voice`]. False for a voice that is not there, and for null.
#[no_mangle]
pub unsafe extern "C" fn dspr_ears_reset_voice(ears: *mut dspr_ears, voice: usize) -> bool {
    unsafe { ears.as_mut() }.is_some_and(|ears| ears.0.reset_voice(voice))
}
/// Ends it. Null is allowed.
#[no_mangle]
pub unsafe extern "C" fn dspr_ears_free(ears: *mut dspr_ears) {
    if !ears.is_null() {
        drop(unsafe { Box::from_raw(ears) });
    }
}

/// The filters of a measured head, for many voices.
pub struct dspr_ear_filters(EarFilters);

/// See [`EarFilters::new`]. `model` as in [`dspr_ears_new`].
#[no_mangle]
pub extern "C" fn dspr_ear_filters_new(rate: f64, model: u32) -> *mut dspr_ear_filters {
    let Some(model) = [Model::Ku100, Model::Kemar].get(model as usize).copied() else { return core::ptr::null_mut() };
    Box::into_raw(Box::new(dspr_ear_filters(EarFilters::new(rate, model))))
}
/// See [`EarFilters::add`]. `buses` holds 16 numbers for each frame; it and `stereo` must not have a common part.
#[no_mangle]
pub unsafe extern "C" fn dspr_ear_filters_add(filters: *mut dspr_ear_filters, buses: *const f32, stereo: *mut f32, count: usize) {
    if let (Some(filters), false, false) = (unsafe { filters.as_mut() }, buses.is_null(), stereo.is_null()) {
        // SAFETY: the caller promises `count` frames at both places.
        unsafe { filters.0.add(from_raw_parts(buses.cast(), count), from_raw_parts_mut(stereo.cast(), count)) }
    }
}
/// See [`EarFilters::reset`].
#[no_mangle]
pub unsafe extern "C" fn dspr_ear_filters_reset(filters: *mut dspr_ear_filters) {
    if let Some(filters) = unsafe { filters.as_mut() } {
        filters.0.reset();
    }
}
/// Ends it. Null is allowed.
#[no_mangle]
pub unsafe extern "C" fn dspr_ear_filters_free(filters: *mut dspr_ear_filters) {
    if !filters.is_null() {
        drop(unsafe { Box::from_raw(filters) });
    }
}

/// See [`space::direction`]; writes to `toward`. Does nothing if one of the pointers is null.
#[no_mangle]
pub unsafe extern "C" fn dspr_direction(
    listener: *const [f64; 3],
    front: *const [f64; 3],
    up: *const [f64; 3],
    source: *const [f64; 3],
    toward: *mut [f64; 3],
) {
    if let (Some(a), Some(b), Some(c), Some(d), Some(to)) = unsafe { (listener.as_ref(), front.as_ref(), up.as_ref(), source.as_ref(), toward.as_mut()) } {
        *to = space::direction(*a, *b, *c, *d);
    }
}
