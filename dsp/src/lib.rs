//! The sound of Azul: guitar -> acoustic amp (+ synth) -> chorus -> delay -> reverb -> output.
//!
//! This crate knows nothing about windows, plugins or audio devices. It takes
//! one mono guitar signal and returns stereo, one sample at a time.

mod amp;
mod chorus;
mod delay;
mod filter;
mod octave;
mod reverb;
mod synth;

use amp::Amp;
use chorus::Chorus;
use delay::Delay;
pub use reverb::Space;
use reverb::Reverb;
use synth::Synth;

/// Every knob, in the units the knob shows. Amounts and mixes are 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub input_db: f32,
    pub output_db: f32,

    pub amp_on: bool,
    pub body: f32,
    pub bass_db: f32,
    pub mid_db: f32,
    pub treble_db: f32,

    pub synth_on: bool,
    pub synth_blend: f32,
    pub synth_swell: f32,

    pub chorus_on: bool,
    pub chorus_hz: f32,
    pub chorus_depth: f32,
    pub chorus_mix: f32,
    pub chorus_width: f32,

    pub delay_on: bool,
    pub delay_ms: f32,
    pub repeats: f32,
    pub delay_mix: f32,

    pub reverb_on: bool,
    pub space: Space,
    pub pre_ms: f32,
    pub size: f32,
    pub decay_s: f32,
    pub tone_hz: f32,
    pub low_cut_hz: f32,
    pub modulation: f32,
    pub shimmer: f32,
    pub hold: bool,
    pub reverb_mix: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            input_db: 0.0,
            output_db: 0.0,
            amp_on: true,
            body: 0.5,
            bass_db: 0.0,
            mid_db: 0.0,
            treble_db: 0.0,
            synth_on: false,
            synth_blend: 0.4,
            synth_swell: 0.15,
            chorus_on: false,
            chorus_hz: 0.8,
            chorus_depth: 0.5,
            chorus_mix: 0.5,
            chorus_width: 0.5,
            delay_on: true,
            delay_ms: 380.0,
            repeats: 0.3,
            delay_mix: 0.15,
            reverb_on: true,
            space: Space::Hall,
            pre_ms: 0.0,
            size: 0.7,
            decay_s: 4.0,
            tone_hz: 5000.0,
            low_cut_hz: 110.0,
            modulation: 0.4,
            shimmer: 0.0,
            hold: false,
            reverb_mix: 0.3,
        }
    }
}

/// Glides a value to its target so that turning a knob doesn't click.
#[derive(Clone, Copy)]
pub(crate) struct Glide {
    now: f32,
    target: f32,
    coef: f32,
}

impl Glide {
    pub fn new(value: f32, ms: f32, sr: f32) -> Self {
        let coef = 1.0 - (-1000.0 / (ms * sr)).exp();
        Self { now: value, target: value, coef }
    }
    pub fn set(&mut self, target: f32) {
        self.target = target;
    }
    pub fn next(&mut self) -> f32 {
        self.now += (self.target - self.now) * self.coef;
        self.now
    }
}

pub(crate) fn db(v: f32) -> f32 {
    10f32.powf(v / 20.0)
}

pub struct Engine {
    input: Glide,
    output: Glide,
    amp: Amp,
    synth: Synth,
    chorus: Chorus,
    delay: Delay,
    reverb: Reverb,
}

impl Engine {
    /// Allocates everything up front. `process` never allocates.
    pub fn new(sample_rate: f32, s: &Settings) -> Self {
        Self {
            input: Glide::new(db(s.input_db), 20.0, sample_rate),
            output: Glide::new(db(s.output_db), 20.0, sample_rate),
            amp: Amp::new(sample_rate, s),
            synth: Synth::new(sample_rate, s),
            chorus: Chorus::new(sample_rate, s),
            delay: Delay::new(sample_rate, s),
            reverb: Reverb::new(sample_rate, s),
        }
    }

    /// Call once per audio block with the current knob positions.
    pub fn set(&mut self, s: &Settings) {
        self.input.set(db(s.input_db));
        self.output.set(db(s.output_db));
        self.amp.set(s);
        self.synth.set(s);
        self.chorus.set(s);
        self.delay.set(s);
        self.reverb.set(s);
    }

    pub fn process(&mut self, guitar: f32) -> (f32, f32) {
        // A bad sample from a host would otherwise circulate in the reverb forever.
        let guitar = if guitar.is_finite() { guitar.clamp(-8.0, 8.0) } else { 0.0 };
        let guitar = guitar * self.input.next();
        let x = self.amp.process(guitar) + self.synth.process(guitar);
        let (l, r) = self.chorus.process(x);
        let (l, r) = self.delay.process(l, r);
        let (l, r) = self.reverb.process(l, r);
        let g = self.output.next();
        (ceiling(l * g), ceiling(r * g))
    }
}

/// Untouched up to 0.8, then bends smoothly and never passes 1.0.
fn ceiling(x: f32) -> f32 {
    let a = x.abs();
    if a <= 0.8 { x } else { x.signum() * (0.8 + 0.2 * ((a - 0.8) / 0.2).tanh()) }
}
