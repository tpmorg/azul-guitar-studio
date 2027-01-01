//! The sound of Azul: guitar -> acoustic amp (+ synth) -> chorus -> delay -> reverb -> looper -> output.
//!
//! This crate knows nothing about windows, plugins or audio devices. It takes
//! one mono guitar signal and returns stereo, one sample at a time.

mod amp;
mod chorus;
mod delay;
mod filter;
mod looper;
mod octave;
mod reverb;
mod synth;

use amp::Amp;
use chorus::Chorus;
use delay::Delay;
pub use looper::{Frame, Looper, MAX_LAYERS, MAX_SECONDS, Mode};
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

    pub loop_db: f32,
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
            loop_db: 0.0,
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

/// `Clone` for parts that own memory. `clone_from` copies into the memory that is
/// already there, which makes it safe while playing; the derived one doesn't.
macro_rules! copies {
    ($part:ident: $($field:ident),+ $(,)?) => {
        impl Clone for $part {
            fn clone(&self) -> Self {
                Self { $($field: self.$field.clone()),+ }
            }
            fn clone_from(&mut self, from: &Self) {
                $(self.$field.clone_from(&from.$field);)+
            }
        }
    };
}
pub(crate) use copies;

pub(crate) fn db(v: f32) -> f32 {
    10f32.powf(v / 20.0)
}

/// The guitar's whole path, up to the looper.
pub(crate) struct Effects {
    input: Glide,
    amp: Amp,
    synth: Synth,
    chorus: Chorus,
    delay: Delay,
    reverb: Reverb,
}

copies!(Effects: input, amp, synth, chorus, delay, reverb);

impl Effects {
    fn new(sample_rate: f32, s: &Settings) -> Self {
        Self {
            input: Glide::new(db(s.input_db), 20.0, sample_rate),
            amp: Amp::new(sample_rate, s),
            synth: Synth::new(sample_rate, s),
            chorus: Chorus::new(sample_rate, s),
            delay: Delay::new(sample_rate, s),
            reverb: Reverb::new(sample_rate, s),
        }
    }

    fn set(&mut self, s: &Settings) {
        self.input.set(db(s.input_db));
        self.amp.set(s);
        self.synth.set(s);
        self.chorus.set(s);
        self.delay.set(s);
        self.reverb.set(s);
    }

    fn process(&mut self, guitar: f32) -> (f32, f32) {
        let guitar = guitar * self.input.next();
        let x = self.amp.process(guitar) + self.synth.process(guitar);
        let (l, r) = self.chorus.process(x);
        let (l, r) = self.delay.process(l, r);
        self.reverb.process(l, r)
    }
}

pub struct Engine {
    sample_rate: f32,
    settings: Settings,
    fx: Effects,
    output: Glide,
    loop_level: Glide,
    pub looper: Looper,
}

impl Engine {
    /// Allocates everything up front. `process` never allocates.
    pub fn new(sample_rate: f32, s: &Settings) -> Self {
        Self {
            sample_rate,
            settings: *s,
            fx: Effects::new(sample_rate, s),
            output: Glide::new(db(s.output_db), 20.0, sample_rate),
            loop_level: Glide::new(db(s.loop_db), 20.0, sample_rate),
            looper: Looper::new(sample_rate, s),
        }
    }

    /// Starts again with silent effects. A loop is kept, unless the sample rate
    /// is new, because then it would play at the wrong pitch.
    pub fn reset(&mut self, sample_rate: f32, s: &Settings) {
        if sample_rate != self.sample_rate {
            *self = Self::new(sample_rate, s);
            return;
        }
        self.fx = Effects::new(sample_rate, s);
        self.looper.interrupt();
        self.set(s);
    }

    /// Call once per audio block with the current knob positions.
    pub fn set(&mut self, s: &Settings) {
        self.settings = *s;
        self.output.set(db(s.output_db));
        self.loop_level.set(db(s.loop_db));
        self.fx.set(s);
    }

    /// The looper's button was tapped, `age` samples before the next one.
    pub fn tap(&mut self, age: usize) {
        self.looper.tap(age, &self.fx, &self.settings);
    }

    /// The same for its layer button.
    pub fn tap_layer(&mut self, age: usize) {
        self.looper.tap_layer(age, &self.fx, &self.settings);
    }

    /// Stops the looper, `age` samples before the next one.
    pub fn stop(&mut self, age: usize) {
        self.looper.stop_now(age, &self.fx, &self.settings);
    }

    pub fn process(&mut self, guitar: f32) -> (f32, f32) {
        // A bad sample from a host would otherwise circulate in the reverb forever.
        let guitar = if guitar.is_finite() { guitar.clamp(-8.0, 8.0) } else { 0.0 };
        let (l, r) = self.fx.process(guitar);
        let [a, b] = self.looper.process(guitar, [l, r], &self.fx, &self.settings);
        let (g, k) = (self.output.next(), self.loop_level.next());
        (ceiling((l + a * k) * g), ceiling((r + b * k) * g))
    }
}

/// Untouched up to 0.8, then bends smoothly and never passes 1.0.
fn ceiling(x: f32) -> f32 {
    let a = x.abs();
    if a <= 0.8 { x } else { x.signum() * (0.8 + 0.2 * ((a - 0.8) / 0.2).tanh()) }
}
