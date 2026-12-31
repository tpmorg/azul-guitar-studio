//! A soft synth voice that sings along with single notes, behind the guitar.
//!
//! It is built from pure tones: one at the note's pitch and a few quiet ones at
//! two, three, four times that pitch. Few of them sounds like a flute; more of
//! them sounds like the brassy guitar synths of the 1980s. It follows how hard
//! you play, and goes quiet when it hears a chord.

use crate::filter::Biquad;
use crate::follow::Follower;
use crate::{Glide, Settings};
use std::f32::consts::TAU;

const TONES: usize = 14;
const FLUTE: [f32; 4] = [1.0, 0.2, 0.09, 0.025];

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
    breath: Biquad,
    since: usize,
    on: Glide,
    level: Glide,
    bright: Glide,
}

impl Synth {
    pub fn new(sr: f32, s: &Settings) -> Self {
        let coef = |ms: f32| 1.0 - (-1000.0 / (ms * sr)).exp();
        let mut breath = Biquad::default();
        breath.band_pass(880.0, 1.2, sr);
        Self {
            sr,
            follower: Follower::new(sr),
            loud: 0.0,
            up: coef(6.0),
            down: coef(180.0),
            swell_in: coef(28.0),
            fade_out: coef(60.0),
            swell: [0.0; 2],
            pitch: Glide::new(220f32.log2(), 7.0, sr),
            singing: false,
            phase: 0.0,
            seed: 1,
            breath,
            since: 0,
            on: Glide::new(f32::from(u8::from(s.synth_on)), 30.0, sr),
            level: Glide::new(s.synth_level, 30.0, sr),
            bright: Glide::new(s.synth_bright, 30.0, sr),
        }
    }

    pub fn set(&mut self, s: &Settings) {
        self.on.set(f32::from(u8::from(s.synth_on)));
        self.level.set(s.synth_level.clamp(0.0, 1.0));
        self.bright.set(s.synth_bright.clamp(0.0, 1.0));
    }

    /// Takes the plain guitar and returns only the synth.
    pub fn process(&mut self, guitar: f32) -> f32 {
        let on = self.on.next();
        let (level, bright) = (self.level.next(), self.bright.next());
        let note = self.follower.process(guitar);
        let size = guitar.abs();
        self.loud += (size - self.loud) * if size > self.loud { self.up } else { self.down };

        if let Some(hz) = note {
            self.pitch.set(hz.log2());
            // A note out of silence starts on pitch instead of sliding to it.
            if !self.singing && self.swell[1] < 0.05 {
                self.pitch.now = hz.log2();
            }
        }
        self.singing = note.is_some();
        // Quiet playing is lifted, so the voice sustains longer than the string.
        let target = if self.singing { (self.loud * 2.5).min(1.0).powf(0.6) } else { 0.0 };
        let mut x = target;
        for s in &mut self.swell {
            *s += (x - *s) * if x > *s { self.swell_in } else { self.fade_out };
            x = *s;
        }
        let hz = self.pitch.next().exp2();
        self.phase = (self.phase + hz / self.sr).fract();
        if x * on < 1e-6 {
            return 0.0;
        }

        // sin(n+1) follows from the two before it, so only one sine is computed.
        let (sin, cos) = (self.phase * TAU).sin_cos();
        let (mut before, mut now) = (0.0, sin);
        let mut tone = 0.0;
        // Playing harder opens the brighter tone up, like blowing harder.
        let open = 0.45 + 0.4 * x;
        let mut fall = 1.0;
        for n in 1..=TONES {
            // Fade tones out before the top of the range, where they'd fold back.
            let room = ((0.42 * self.sr - hz * n as f32) / 1000.0).clamp(0.0, 1.0);
            let flute = FLUTE.get(n - 1).copied().unwrap_or(0.0);
            let brass = fall / (n as f32).sqrt();
            tone += now * room * (flute + (brass - flute) * bright);
            fall *= open;
            (before, now) = (now, 2.0 * cos * now - before);
        }
        self.seed = self.seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let noise = self.seed as f32 / u32::MAX as f32 * 2.0 - 1.0;
        if self.since == 0 {
            self.breath.band_pass((hz * 2.0).min(6000.0), 1.2, self.sr);
        }
        self.since = (self.since + 1) % 256;
        let air = self.breath.process(noise) * 0.09 * (1.0 - 0.7 * bright);
        (tone + air) * x * level * on * 0.5
    }
}
