//! A big, lush hall with optional shimmer.
//!
//! The sound is first smeared by four short echoes per side (diffusion), then
//! goes round eight delay lines that all feed each other (a "feedback delay
//! network"). Each trip loses a little level, which sets the decay, and a
//! little treble, which sets the tone. The lines drift slowly in length so the
//! tail never sounds metallic.
//!
//! Shimmer takes the tail, raises it an octave, and feeds it back in at the
//! start, so the glow builds up over time.

use std::f32::consts::{PI, TAU};

use crate::delay::Line;
use crate::filter::{Biquad, Soften};
use crate::{Glide, Settings};

const N: usize = 8;
/// Line lengths in ms at full size. Unrelated numbers avoid audible pitches.
const LINES: [f32; N] = [61.3, 68.9, 77.7, 86.1, 94.7, 103.9, 113.3, 127.1];
const SMEAR: [[f32; 4]; 2] = [[4.77, 3.59, 12.73, 9.31], [5.13, 3.91, 11.87, 8.67]];
const DRIFT_MS: f32 = 0.35;
const MIN_SIZE: f32 = 0.3;
/// Level that brings the tail to about the level of the guitar at full mix.
const WET: f32 = 0.55;

struct Smear {
    line: Line,
    len: f32,
}

impl Smear {
    fn process(&mut self, x: f32) -> f32 {
        let old = self.line.read(self.len - 1.0);
        let v = x - old * 0.62;
        self.line.write(v);
        old + v * 0.62
    }
}

/// Raises pitch an octave by playing short overlapping slices at double speed.
struct OctaveUp {
    line: Line,
    window: f32,
    phase: f32,
}

impl OctaveUp {
    fn new(sr: f32) -> Self {
        let window = 0.09 * sr;
        Self { line: Line::new(window + 2.0), window, phase: 0.0 }
    }
    fn process(&mut self, x: f32) -> f32 {
        self.line.write(x);
        self.phase = (self.phase + 1.0 / self.window).fract();
        let mut y = 0.0;
        for p in [self.phase, (self.phase + 0.5).fract()] {
            // The read point runs from the past to now, twice as fast as time.
            y += self.line.read((1.0 - p) * self.window) * (PI * p).sin().powi(2);
        }
        y
    }
}

pub struct Reverb {
    sr: f32,
    smear: [[Smear; 4]; 2],
    lines: [Line; N],
    damp: [Soften; N],
    drift: [(f32, f32); N],
    drift_cos_sin: (f32, f32),
    gains: [f32; N],
    low_cut: [Biquad; 2],
    octave: [OctaveUp; 2],
    octave_soften: [Soften; 2],
    last: (f32, f32),
    size: Glide,
    decay: Glide,
    tone: Glide,
    shimmer: Glide,
    mix: Glide,
    send: Glide,
    count: u32,
}

const STEP: u32 = 32;

impl Reverb {
    pub fn new(sr: f32, s: &Settings) -> Self {
        let ms = sr / 1000.0;
        let mut low_cut = [Biquad::default(); 2];
        low_cut.iter_mut().for_each(|f| f.high_pass(110.0, 0.707, sr));
        let mut octave_soften = [Soften::default(); 2];
        octave_soften.iter_mut().for_each(|f| f.set(3500.0, sr));
        let slow = sr / STEP as f32;
        // One shared slow rotation; each line starts at a different point.
        let w = TAU * 0.6 / slow;
        let mut r = Self {
            sr,
            smear: SMEAR.map(|side| {
                side.map(|t| Smear { line: Line::new(t * ms), len: t * ms })
            }),
            lines: LINES.map(|t| Line::new((t + DRIFT_MS) * ms + 2.0)),
            damp: [Soften::default(); N],
            drift: std::array::from_fn(|i| (i as f32 * TAU / N as f32).sin_cos()),
            drift_cos_sin: (w.cos(), w.sin()),
            gains: [0.0; N],
            low_cut,
            octave: [OctaveUp::new(sr), OctaveUp::new(sr)],
            octave_soften,
            last: (0.0, 0.0),
            size: Glide::new(s.size, 150.0, sr),
            decay: Glide::new(s.decay_s.max(0.1), 50.0, slow),
            tone: Glide::new(s.tone_hz, 50.0, slow),
            shimmer: Glide::new(s.shimmer, 30.0, sr),
            mix: Glide::new(s.reverb_mix, 20.0, sr),
            send: Glide::new(f32::from(u8::from(s.reverb_on)), 20.0, sr),
            count: 0,
        };
        r.set(s);
        r
    }

    pub fn set(&mut self, s: &Settings) {
        self.size.set(s.size.clamp(0.0, 1.0));
        self.decay.set(s.decay_s.max(0.1));
        self.tone.set(s.tone_hz);
        self.shimmer.set(s.shimmer.clamp(0.0, 1.0));
        self.mix.set(s.reverb_mix);
        // Turning it off stops feeding it, so the tail rings out.
        self.send.set(f32::from(u8::from(s.reverb_on)));
    }

    fn slow_step(&mut self, scale: f32) {
        let decay = self.decay.next();
        let tone = self.tone.next();
        for i in 0..N {
            // Level after one trip, so that the tail falls 60 dB in `decay` seconds.
            let trip = LINES[i] * scale / 1000.0;
            self.gains[i] = 10f32.powf(-3.0 * trip / decay);
            self.damp[i].set(tone, self.sr);
        }
        let (c, s) = self.drift_cos_sin;
        for d in &mut self.drift {
            *d = (d.0 * c + d.1 * s, d.1 * c - d.0 * s);
            // Undo rounding error so the drift neither grows nor dies out.
            let fix = 1.5 - 0.5 * (d.0 * d.0 + d.1 * d.1);
            *d = (d.0 * fix, d.1 * fix);
        }
    }

    pub fn process(&mut self, l: f32, r: f32) -> (f32, f32) {
        let scale = MIN_SIZE + (1.0 - MIN_SIZE) * self.size.next();
        if self.count == 0 {
            self.slow_step(scale);
            self.count = STEP;
        }
        self.count -= 1;
        let ms = self.sr / 1000.0;

        let send = self.send.next();
        let glow = self.shimmer.next() * 0.55;
        let up = [self.last.0, self.last.1];
        let mut feed = [l * send, r * send];
        for side in 0..2 {
            let high = self.octave_soften[side].process(self.octave[side].process(up[side]));
            // tanh keeps the shimmer loop from ever running away.
            let mut x = self.low_cut[side].process(feed[side] + (high * glow).tanh());
            for s in &mut self.smear[side] {
                x = s.process(x);
            }
            feed[side] = x;
        }

        let mut v = [0.0; N];
        let mut sum = 0.0;
        for i in 0..N {
            // Ramp the drift across the step instead of jumping.
            let back = (LINES[i] * scale + DRIFT_MS * self.drift_now(i)) * ms - 1.0;
            v[i] = self.damp[i].process(self.lines[i].read(back)) * self.gains[i];
            sum += v[i];
        }
        // Householder mix: every line feeds every other, and no energy is added.
        let share = sum * 2.0 / N as f32;
        for i in 0..N {
            self.lines[i].write(v[i] - share + feed[i % 2] * 0.5);
        }
        let wet_l = (v[0] - v[2] + v[4] - v[6]) * WET;
        let wet_r = (v[1] - v[3] + v[5] - v[7]) * WET;
        self.last = (wet_l, wet_r);

        // The guitar stays at full level until half way, then fades.
        let mix = self.mix.next();
        let dry = (2.0 - 2.0 * mix).min(1.0);
        let wet = (2.0 * mix).min(1.0);
        (l * dry + wet_l * wet, r * dry + wet_r * wet)
    }

    fn drift_now(&self, i: usize) -> f32 {
        let (s0, c0) = self.drift[i];
        let (c, s) = self.drift_cos_sin;
        let t = (STEP - 1 - self.count) as f32 / STEP as f32;
        s0 + (s0 * c + c0 * s - s0) * t
    }
}
