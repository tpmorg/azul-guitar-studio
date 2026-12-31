//! A quiet tin whistle that plays along with single notes, an octave up.
//!
//! It is built from pure tones, one at the note's pitch and a few quiet ones
//! above it, plus breath: noise that the pipe itself tunes, with a short puff
//! ("chiff") where a note starts. It follows how hard you play, and goes quiet
//! when it hears a chord.

use crate::filter::Biquad;
use crate::follow::Follower;
use crate::{Glide, Settings};
use std::f32::consts::TAU;

const TONES: [f32; 5] = [1.0, 0.32, 0.07, 0.05, 0.01];
/// Steady breath, and the extra puff that starts a note.
const AIR: f32 = 0.12;
const CHIFF: f32 = 0.5;
/// How sharply the pipe tunes the breath.
const FOCUS: f32 = 4.0;
/// A note starts this many octaves flat and rises into place.
const SCOOP: f32 = 0.02;
/// Vibrato depth in octaves, about two cents. Only comes in on held notes.
const VIBRATO: f32 = 0.002;
/// Blend is squared, so the quiet part of the knob has the finest control.
const LOUDEST: f32 = 0.8;

pub struct Whistle {
    sr: f32,
    follower: Follower,
    // Rises fast and falls slowly, to track how loud the string is.
    loud: f32,
    up: f32,
    down: f32,
    swell_in: f32,
    fade_out: f32,
    swell: [f32; 2],
    // In octaves, so slides sound even.
    pitch: Glide,
    singing: bool,
    phase: f32,
    seed: u32,
    // The pipe tunes breath around its own pitch and around its third tone.
    breath: [Biquad; 2],
    since: usize,
    puff: f32,
    held: f32,
    wave: f32,
    on: Glide,
    blend: Glide,
}

impl Whistle {
    pub fn new(sr: f32, s: &Settings) -> Self {
        let coef = |ms: f32| 1.0 - (-1000.0 / (ms * sr)).exp();
        Self {
            sr,
            follower: Follower::new(sr),
            loud: 0.0,
            up: coef(6.0),
            down: coef(180.0),
            swell_in: coef(9.0),
            fade_out: coef(60.0),
            swell: [0.0; 2],
            pitch: Glide::new(220f32.log2(), 7.0, sr),
            singing: false,
            phase: 0.0,
            seed: 1,
            breath: [Biquad::default(); 2],
            since: 0,
            puff: 0.0,
            held: 0.0,
            wave: 0.0,
            on: Glide::new(f32::from(u8::from(s.whistle_on)), 30.0, sr),
            blend: Glide::new(s.whistle_blend, 30.0, sr),
        }
    }

    pub fn set(&mut self, s: &Settings) {
        self.on.set(f32::from(u8::from(s.whistle_on)));
        self.blend.set(s.whistle_blend.clamp(0.0, 1.0));
    }

    /// Takes the plain guitar and returns only the whistle.
    pub fn process(&mut self, guitar: f32) -> f32 {
        let on = self.on.next();
        let blend = self.blend.next();
        if on < 1e-4 {
            self.singing = false;
            self.swell = [0.0; 2];
            return 0.0;
        }
        let note = self.follower.process(guitar);
        let size = guitar.abs();
        self.loud += (size - self.loud) * if size > self.loud { self.up } else { self.down };

        if let Some(hz) = note {
            let to = hz.log2();
            let leap = (to - self.pitch.target).abs() > 0.06;
            self.pitch.set(to);
            if leap || !self.singing {
                self.puff = 1.0;
                self.held = 0.0;
            }
            // A note out of silence starts on pitch instead of sliding to it.
            if !self.singing && self.swell[1] < 0.05 {
                self.pitch.now = to;
            }
        }
        self.singing = note.is_some();
        self.puff -= self.puff * 1000.0 / (35.0 * self.sr);
        self.held += 1.0 / self.sr;
        // Quiet playing is lifted, so the voice sustains longer than the string.
        let target = if self.singing { (self.loud * 2.5).min(1.0).powf(0.6) } else { 0.0 };
        let mut x = target;
        for s in &mut self.swell {
            *s += (x - *s) * if x > *s { self.swell_in } else { self.fade_out };
            x = *s;
        }
        self.wave = (self.wave + 5.3 / self.sr).fract();
        let wobble = (self.wave * TAU).sin() * ((self.held - 0.3) * 2.5).clamp(0.0, 1.0);
        let hz = (self.pitch.next() + 1.0 + wobble * VIBRATO - self.puff * SCOOP).exp2();
        self.phase = (self.phase + hz / self.sr).fract();
        if x * on < 1e-6 {
            return 0.0;
        }

        // Each tone follows from the two before it, so only one sine is computed.
        let (sin, cos) = (self.phase * TAU).sin_cos();
        let (mut before, mut now) = (0.0, sin);
        let mut tone = 0.0;
        for (n, amount) in TONES.iter().enumerate() {
            // Fade tones out before the top of the range, where they'd fold back.
            let room = ((0.42 * self.sr - hz * (n + 1) as f32) / 1000.0).clamp(0.0, 1.0);
            // Playing harder brightens it, like blowing harder.
            tone += now * room * amount * if n == 0 { 1.0 } else { 0.5 + x };
            (before, now) = (now, 2.0 * cos * now - before);
        }

        self.seed = self.seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let noise = self.seed as f32 / u32::MAX as f32 * 2.0 - 1.0;
        if self.since == 0 {
            self.breath[0].band_pass(hz, FOCUS, self.sr);
            self.breath[1].band_pass((hz * 3.0).min(9000.0), FOCUS * 0.4, self.sr);
        }
        self.since = (self.since + 1) % 256;
        // Narrow bands let less noise through, more so for low notes. Even that out.
        let even = (0.05 * self.sr * FOCUS / hz).sqrt().min(6.0);
        let tuned = self.breath[0].process(noise) * even;
        let hiss = self.breath[1].process(noise) * even * 0.35;
        let air = tuned * AIR + (tuned * 0.5 + hiss) * (AIR * 0.5 + CHIFF * self.puff);
        // A little unsteadiness in the breath also moves the tone.
        (tone * (1.0 + 0.25 * AIR * tuned.clamp(-1.0, 1.0)) + air) * x * blend * blend * LOUDEST * on * 0.5
    }
}
