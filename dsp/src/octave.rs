//! Raises everything it hears by an octave, chords included, for the shimmer.
//!
//! The sound is split into bands a semitone wide. In each band, squaring the
//! wave's position doubles how fast it turns, which is exactly an octave up.
//! There are no chopped slices, so there is no flutter.

use crate::filter::Biquad;
use crate::synth::C;
use std::f32::consts::TAU;

const LOWEST: f32 = 110.0;
const BANDS: usize = 52;
/// Nothing in here goes above 4.5 kHz, so the bands can run slowly.
const RATE: f32 = 12_000.0;
const TINY: f32 = 1e-12;

#[derive(Clone, Copy, Default)]
struct Band {
    spin: C,
    keep: f32,
    /// Turn the pitch error, in radians per sample, into bandwidths and semitones.
    per_width: f32,
    per_step: f32,
    tilt: f32,
    a: C,
    b: C,
}

#[derive(Clone)]
pub struct OctaveUp {
    every: usize,
    count: usize,
    before: [Biquad; 2],
    after: [Biquad; 2],
    from: f32,
    to: f32,
    bands: [Band; BANDS],
}

impl OctaveUp {
    pub fn new(full: f32) -> Self {
        let every = ((full / RATE).round() as usize).max(1);
        let sr = full / every as f32;
        let (mut before, mut after) = ([Biquad::default(); 2], [Biquad::default(); 2]);
        for (n, q) in [0.54, 1.31].into_iter().enumerate() {
            before[n].low_pass(2800.0, q, full);
            after[n].low_pass(4200.0, q, full);
        }
        let mut bands = [Band::default(); BANDS];
        for (n, b) in bands.iter_mut().enumerate() {
            let hz = LOWEST * (n as f32 / 12.0).exp2();
            let width = 4.0 + 0.03 * hz;
            let (im, re) = (TAU * hz / sr).sin_cos();
            b.keep = (-TAU * width / sr).exp();
            b.spin = C { re, im };
            b.per_width = sr / (TAU * width);
            b.per_step = sr / (TAU * hz * 0.0578);
            // Softer towards the top, so the glow never gets glassy.
            b.tilt = 1.0 / (1.0 + (hz / 900.0).powi(2)).sqrt();
        }
        Self { every, count: 0, before, after, from: 0.0, to: 0.0, bands }
    }

    pub fn clear(&mut self) {
        for b in &mut self.bands {
            (b.a, b.b) = (C::default(), C::default());
        }
        (self.from, self.to) = (0.0, 0.0);
    }

    pub fn process(&mut self, x: f32) -> f32 {
        let x = self.before.iter_mut().fold(x + TINY, |x, f| f.process(x));
        self.count += 1;
        if self.count >= self.every {
            self.count = 0;
            self.from = self.to;
            self.to = self.raise(x);
        }
        let y = self.from + (self.to - self.from) * self.count as f32 / self.every as f32;
        self.after.iter_mut().fold(y + TINY, |y, f| f.process(y))
    }

    fn raise(&mut self, x: f32) -> f32 {
        // Two spare places on each side save checking for the ends.
        let mut power = [TINY * TINY; BANDS + 4];
        let mut before = [C::default(); BANDS];
        for (n, b) in self.bands.iter_mut().enumerate() {
            let gain = 1.0 - b.keep;
            let a = b.a.times(b.spin);
            before[n] = b.b.times(b.spin);
            b.a = C { re: a.re * b.keep + (x + TINY) * 2.0 * gain, im: a.im * b.keep };
            b.b = C { re: before[n].re * b.keep + b.a.re * gain, im: before[n].im * b.keep + b.a.im * gain };
            power[n + 2] = b.b.size2();
        }
        let mut sum = 0.0;
        for (n, b) in self.bands.iter().enumerate() {
            let here = power[n + 2];
            if here < 1e-14 {
                continue;
            }
            // How far off centre the sound is. Each band only speaks for its own
            // semitone, and undoes its own lag, so neighbours add up cleanly.
            let off = b.b.times(before[n].conj()).im / before[n].size2().max(1e-16);
            let share = 1.0 - (off * b.per_step).abs();
            if share <= 0.0 {
                continue;
            }
            // A band between two notes hears both, and would make a wrong note in
            // the middle. It steps back for its louder neighbours.
            let near = power[n].max(power[n + 1]).max(power[n + 3]).max(power[n + 4]);
            let share = share * (here / near).min(1.0);
            let step = C { re: 1.0, im: off * b.per_width };
            let z = b.b.times(step).times(step);
            sum += (z.re * z.re - z.im * z.im) / z.size2().max(1e-16).sqrt() * share * b.tilt;
        }
        sum
    }
}
