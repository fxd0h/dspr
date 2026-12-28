// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 fxd0h <weimaraner@gmail.com>

//! Sounds at places: how loud they are over a distance, how their pitch changes when they move, and on which side they are.
//!
//! These functions make settings: compute them once for each block and let the effects move there. The formula for the pitch is
//! that of the Doppler effect in textbooks of physics, and those for the distance are the three that games commonly use.
//!
//! ```
//! use dspr::{pan, space, Mixer, Quality, Resampler};
//!
//! let (car, its_speed) = ([-30.0, 2.0, 0.0], [25.0, 0.0, 0.0]);      // metres, metres in a second
//! let (ear, right) = ([0.0; 3], [1.0, 0.0, 0.0]);
//!
//! let seen = space::seen_from(ear, right, car);
//! let gain = space::Distance::default().gain(seen.distance) as f32;
//! let speed = space::doppler(space::SOUND, ear, [0.0; 3], car, its_speed);
//! assert!(speed > 1.07 && seen.side < -0.99);                        // it comes nearer, from the left
//!
//! let mut engine = Resampler::<1>::new(Quality::Quick, 1.0);
//! let mut mixer = Mixer::<1>::new([0.0; 2]);
//! engine.move_to(0, speed, 256);
//! mixer.move_to(0, pan(seen.side).map(|side| side * gain), 256);
//! ```

use crate::design::limited;
use crate::math::{exp2, log2};

/// The speed of sound in air at 20 degrees, in metres in a second.
pub const SOUND: f64 = 343.2;

/// How a sound gets quieter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub enum Fall {
    /// `nearest / (nearest + rolloff (d - nearest))`: with a rolloff of 1 half the level for twice the distance, as in the open air.
    Inverse,
    /// `1 - rolloff (d - nearest) / (farthest - nearest)`: a straight line, to silence with a rolloff of 1.
    Linear,
    /// `(d / nearest)^-rolloff`.
    Power,
}

/// The volume of a sound over its distance. The distance is first limited to the range from `nearest` to `farthest`.
///
/// ```
/// use dspr::space::{Distance, Fall};
///
/// let air = Distance::default();
/// assert_eq!([0.5, 1.0, 2.0, 4.0].map(|metres| air.gain(metres)), [1.0, 1.0, 0.5, 0.25]);
/// let line = Distance { fall: Fall::Linear, farthest: 11.0, ..air };
/// assert_eq!([1.0, 6.0, 11.0].map(|metres| line.gain(metres)), [1.0, 0.5, 0.0]);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
pub struct Distance {
    /// The formula.
    pub fall: Fall,
    /// Up to here the sound has its full level. Above 0.
    pub nearest: f64,
    /// From here on it gets no quieter.
    pub farthest: f64,
    /// How fast it gets quieter, from 0 up.
    pub rolloff: f64,
}

impl Default for Distance {
    /// As in the open air, from 1 to 1,000 metres.
    fn default() -> Self {
        Distance { fall: Fall::Inverse, nearest: 1.0, farthest: 1000.0, rolloff: 1.0 }
    }
}

impl Distance {
    /// The gain at a distance, always from 0 to 1. Settings out of their range are limited, and a distance that is not a number counts as `nearest`.
    pub fn gain(&self, distance: f64) -> f64 {
        let nearest = limited(self.nearest, 1e-9, 1e12);
        let farthest = limited(self.farthest, nearest, 1e15);
        let rolloff = limited(self.rolloff, 0.0, 1e6);
        let d = limited(distance, nearest, farthest);
        let gain = match self.fall {
            Fall::Inverse => nearest / (nearest + rolloff * (d - nearest)),
            Fall::Linear if farthest > nearest => 1.0 - rolloff * (d - nearest) / (farthest - nearest),
            Fall::Linear => 1.0,
            Fall::Power => exp2(-rolloff * log2(d / nearest)),
        };
        limited(gain, 0.0, 1.0)
    }
}

fn less(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// The speed at which a moving sound must be played for a listener who may move too: above 1 while they come nearer. Places in metres, `sound` and the velocities
/// in metres in a second. To make the effect stronger or weaker, multiply both velocities.
///
/// ```
/// use dspr::space::{doppler, SOUND};
///
/// // A car at 30 metres in a second, first 100 metres to the left of a listener who stands, then as far to the right.
/// let pitch = |x| doppler(SOUND, [0.0; 3], [0.0; 3], [x, 4.0, 0.0], [30.0, 0.0, 0.0]);
/// assert!((pitch(-100.0) - 1.096).abs() < 0.001 && (pitch(100.0) - 0.920).abs() < 0.001);
/// ```
///
/// `(sound - l) / (sound - s)`, where l and s are the parts of the two velocities along the line from the source to the listener. They are limited to 0.95 times the
/// speed of sound, so the result lies from 0.025 to 39. It is 1 if the two are at one place or a number is not finite.
pub fn doppler(sound: f64, listener: [f64; 3], its_velocity: [f64; 3], source: [f64; 3], velocity: [f64; 3]) -> f64 {
    let way = less(listener, source);
    let length = dot(way, way).sqrt();
    let most = 0.95 * sound;
    let along = |v: [f64; 3]| dot(v, way) / length;
    let (l, s) = (along(its_velocity), along(velocity));
    if !(length > 0.0 && most > 0.0 && (length + most + l + s).is_finite()) {
        return 1.0;
    }
    (sound - limited(l, -most, most)) / (sound - limited(s, -most, most))
}

/// Where a listener finds a sound.
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
pub struct Seen {
    /// In the unit of the places.
    pub distance: f64,
    /// From -1, straight left, over 0, in front, behind, above or below, to 1, straight right. For [`pan`](crate::pan) and [`Head`](crate::Head).
    pub side: f64,
}

/// Distance and side of a sound. `right` points out of the right ear and may have any length but 0.
pub fn seen_from(listener: [f64; 3], right: [f64; 3], source: [f64; 3]) -> Seen {
    let way = less(source, listener);
    let distance = dot(way, way).sqrt();
    let side = dot(way, right) / (distance * dot(right, right).sqrt());
    // No direction, no side.
    Seen { distance, side: if side.is_nan() { 0.0 } else { limited(side, -1.0, 1.0) } }
}

/// The direction of a sound as a listener sees it: how far to the right, up and to the front, in the unit of the places. For [`Ears`](crate::Ears).
///
/// ```
/// use dspr::space::direction;
///
/// // The listener looks along x, and the sound is behind and above.
/// assert_eq!(direction([0.0; 3], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [-2.0, 0.0, 3.0]), [0.0, 3.0, -2.0]);
/// ```
///
/// `front` points where the listener looks and `up` out of the top of the head; they turn with the head. They may have any length but 0, and `up` need not
/// stand at a right angle to `front`: only the part that does counts. Right is where the right hand is in a world whose axes x, y and z go to the right, to the front and up; in one
/// where z goes to the front and y up, turn the sign of the first number.
pub fn direction(listener: [f64; 3], front: [f64; 3], up: [f64; 3], source: [f64; 3]) -> [f64; 3] {
    let cross = |a: [f64; 3], b: [f64; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let way = less(source, listener);
    let right = cross(front, up);
    [right, cross(right, front), front].map(|axis| {
        let part = dot(way, axis) / dot(axis, axis).sqrt();
        if part.is_finite() {
            part
        } else {
            0.0
        }
    })
}
