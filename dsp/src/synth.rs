//! A soft synth voice that sings along with single notes, behind the guitar.
//!
//! It is built from pure tones, one at the note's pitch and a few quiet ones
//! above it, plus breath: noise that the pipe itself tunes. Which tones, how
//! much breath and how a note starts is what tells one pipe from another. It
//! follows how hard you play, and goes quiet when it hears a chord.

use crate::filter::Biquad;
use crate::follow::Follower;
use crate::{Glide, Settings};
use std::f32::consts::TAU;

/// Which pipe is singing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Voice {
    Flute,
    /// Bright, clean and an octave above the guitar.
    Whistle,
    /// Andean pan pipes. Closed at the end, so only the odd tones sound.
    Pipes,
    /// Andean notched flute: reedier, with a wide slow vibrato.
    Quena,
}

struct Pipe {
    tones: [f32; 6],
    octave: f32,
    /// Steady breath, and the extra puff ("chiff") that starts a note.
    air: f32,
    chiff: f32,
    /// How sharply the pipe tunes the breath.
    focus: f32,
    swell_ms: f32,
    /// Starts this many octaves flat and rises into the note.
    scoop: f32,
    /// Depth in octaves. Only comes in on held notes.
    vibrato: f32,
}

impl Voice {
    fn pipe(self) -> Pipe {
        match self {
            Voice::Flute => Pipe {
                tones: [1.0, 0.2, 0.09, 0.025, 0.0, 0.0],
                octave: 0.0, air: 0.1, chiff: 0.1, focus: 1.5, swell_ms: 28.0, scoop: 0.0, vibrato: 0.0,
            },
            Voice::Whistle => Pipe {
                tones: [1.0, 0.32, 0.07, 0.05, 0.01, 0.0],
                octave: 1.0, air: 0.12, chiff: 0.5, focus: 4.0, swell_ms: 9.0, scoop: 0.02, vibrato: 0.002,
            },
            Voice::Pipes => Pipe {
                tones: [1.0, 0.03, 0.2, 0.01, 0.06, 0.0],
                octave: 0.0, air: 0.55, chiff: 1.8, focus: 5.0, swell_ms: 14.0, scoop: 0.035, vibrato: 0.0015,
            },
            Voice::Quena => Pipe {
                tones: [1.0, 0.5, 0.28, 0.12, 0.06, 0.03],
                octave: 0.0, air: 0.3, chiff: 0.8, focus: 3.0, swell_ms: 20.0, scoop: 0.05, vibrato: 0.007,
            },
        }
    }
}

pub struct Synth {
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
    pipe: Pipe,
    puff: f32,
    held: f32,
    wave: f32,
    on: Glide,
    level: Glide,
}

impl Synth {
    pub fn new(sr: f32, s: &Settings) -> Self {
        let coef = |ms: f32| 1.0 - (-1000.0 / (ms * sr)).exp();
        let pipe = s.synth_voice.pipe();
        Self {
            sr,
            follower: Follower::new(sr),
            loud: 0.0,
            up: coef(6.0),
            down: coef(180.0),
            swell_in: coef(pipe.swell_ms),
            fade_out: coef(60.0),
            swell: [0.0; 2],
            pitch: Glide::new(220f32.log2(), 7.0, sr),
            singing: false,
            phase: 0.0,
            seed: 1,
            breath: [Biquad::default(); 2],
            since: 0,
            pipe,
            puff: 0.0,
            held: 0.0,
            wave: 0.0,
            on: Glide::new(f32::from(u8::from(s.synth_on)), 30.0, sr),
            level: Glide::new(s.synth_level, 30.0, sr),
        }
    }

    pub fn set(&mut self, s: &Settings) {
        self.on.set(f32::from(u8::from(s.synth_on)));
        self.level.set(s.synth_level.clamp(0.0, 1.0));
        self.pipe = s.synth_voice.pipe();
        self.swell_in = 1.0 - (-1000.0 / (self.pipe.swell_ms * self.sr)).exp();
    }

    /// Takes the plain guitar and returns only the synth.
    pub fn process(&mut self, guitar: f32) -> f32 {
        let on = self.on.next();
        let level = self.level.next();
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
        let p = &self.pipe;
        self.wave = (self.wave + 5.3 / self.sr).fract();
        let wobble = (self.wave * TAU).sin() * ((self.held - 0.3) * 2.5).clamp(0.0, 1.0);
        let hz = (self.pitch.next() + p.octave + wobble * p.vibrato - self.puff * p.scoop).exp2();
        self.phase = (self.phase + hz / self.sr).fract();
        if x * on < 1e-6 {
            return 0.0;
        }

        // Each tone follows from the two before it, so only one sine is computed.
        let (sin, cos) = (self.phase * TAU).sin_cos();
        let (mut before, mut now) = (0.0, sin);
        let mut tone = 0.0;
        for (n, amount) in p.tones.iter().enumerate() {
            // Fade tones out before the top of the range, where they'd fold back.
            let room = ((0.42 * self.sr - hz * (n + 1) as f32) / 1000.0).clamp(0.0, 1.0);
            // Playing harder brightens it, like blowing harder.
            tone += now * room * amount * if n == 0 { 1.0 } else { 0.5 + x };
            (before, now) = (now, 2.0 * cos * now - before);
        }

        self.seed = self.seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let noise = self.seed as f32 / u32::MAX as f32 * 2.0 - 1.0;
        if self.since == 0 {
            self.breath[0].band_pass(hz, p.focus, self.sr);
            self.breath[1].band_pass((hz * 3.0).min(9000.0), p.focus * 0.4, self.sr);
        }
        self.since = (self.since + 1) % 256;
        // Narrow bands let less noise through, more so for low notes. Even that out.
        let even = (0.05 * self.sr * p.focus / hz).sqrt().min(6.0);
        let tuned = self.breath[0].process(noise) * even;
        let hiss = self.breath[1].process(noise) * even * 0.35;
        let air = tuned * p.air + (tuned * 0.5 + hiss) * (p.air * 0.5 + p.chiff * self.puff);
        // A little unsteadiness in the breath also moves the tone.
        (tone * (1.0 + 0.25 * p.air * tuned.clamp(-1.0, 1.0)) + air) * x * level * on * 0.5
    }
}
