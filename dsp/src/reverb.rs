//! The reverb: a plate, a hall and a cloud, with shimmer and hold.
//!
//! The sound is first smeared by short echoes (diffusion), then goes round
//! eight delay lines that all feed each other (a "feedback delay network").
//! Each trip loses a little level, which sets the decay, and a little treble,
//! which sets the tone. The lines drift slowly in length so the tail never
//! sounds metallic.
//!
//! The three spaces use the same parts. The plate has short lines, so it is
//! dense at once. The cloud has long lines and a second, much longer smear in
//! front, so it swells in behind the guitar.
//!
//! Shimmer takes the tail, raises it an octave, and feeds it back in at the
//! start, so the glow builds up over time. Hold closes the loop: nothing gets
//! in and nothing is lost, so the tail stays while you play over it.

use std::f32::consts::TAU;

use crate::delay::Line;
use crate::filter::{Biquad, Soften};
use crate::octave::OctaveUp;
use crate::{Glide, Settings, copies};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Space {
    Plate,
    Hall,
    Cloud,
}

/// What makes the spaces different.
#[derive(Clone)]
struct Shape {
    /// Length of the lines at the smallest and the largest size.
    scale: (f32, f32),
    /// How much of the first smear is heard directly, before the tail.
    early: f32,
    /// Fraction of the drift, so that short lines don't sound seasick.
    drift: f32,
    /// Brings the three to about the same loudness.
    level: f32,
}

impl Space {
    fn shape(self) -> Shape {
        match self {
            Space::Plate => Shape { scale: (0.25, 0.62), early: 0.45, drift: 0.8, level: 0.42 },
            Space::Hall => Shape { scale: (0.3, 1.0), early: 0.0, drift: 1.0, level: 0.55 },
            Space::Cloud => Shape { scale: (0.6, MAX_SCALE), early: 0.0, drift: 1.6, level: 0.66 },
        }
    }
}

const N: usize = 8;
const MAX_SCALE: f32 = 1.4;
/// Line lengths in ms at scale 1. Unrelated numbers avoid audible pitches.
const LINES: [f32; N] = [61.3, 68.9, 77.7, 86.1, 94.7, 103.9, 113.3, 127.1];
/// A smear inside each line, so the echoes multiply on every trip.
const INNER: [f32; N] = [13.1, 17.9, 11.3, 19.7, 15.1, 21.3, 16.7, 23.9];
const SMEAR: [[f32; 4]; 2] = [[4.77, 3.59, 12.73, 9.31], [5.13, 3.91, 11.87, 8.67]];
/// The cloud's long smear.
const BLOOM: [[f32; 6]; 2] = [[41.3, 59.9, 83.1, 113.7, 29.3, 151.1], [43.7, 57.1, 86.9, 109.3, 31.7, 146.9]];
/// Drift at full Mod, in ms.
const DRIFT_MS: f32 = 2.2;
/// How strongly the octave is fed back at full shimmer.
const GLOW: f32 = 1.3;
pub const MAX_PRE_MS: f32 = 250.0;

struct Smear {
    line: Line,
    len: f32,
    amount: f32,
}

copies!(Smear: line, len, amount);

impl Smear {
    fn new(ms: f32, longest: f32, amount: f32, sr: f32) -> Self {
        let len = (ms * sr / 1000.0).round();
        Self { line: Line::new(len * longest), len, amount }
    }
    fn process(&mut self, x: f32) -> f32 {
        self.at(x, self.len)
    }
    fn at(&mut self, x: f32, len: f32) -> f32 {
        let old = self.line.read_clean(len - 1.0);
        let v = x - old * self.amount;
        self.line.write(v);
        old + v * self.amount
    }
}

pub struct Reverb {
    sr: f32,
    /// What is playing, and what was asked for. A change fades out and in.
    space: Space,
    wanted: Space,
    shape: Shape,
    fade: Glide,
    pre: [Line; 2],
    smear: [[Smear; 4]; 2],
    bloom: [[Smear; 6]; 2],
    lines: [Line; N],
    inner: [Smear; N],
    damp: [Soften; N],
    drift: [(f32, f32); N],
    turn: [(f32, f32); N],
    /// Where the drift was at the last slow step, to draw a line from.
    drift_from: [f32; N],
    held: bool,
    /// Hold does nothing until it has been let go once, because the tail is empty.
    nothing_to_hold: bool,
    glow: f32,
    gains: [f32; N],
    low_cut: [Biquad; 2],
    octave: OctaveUp,
    last: f32,
    pre_ms: Glide,
    size: Glide,
    decay: Glide,
    tone: Glide,
    low: Glide,
    depth: Glide,
    shimmer: Glide,
    hold: Glide,
    mix: Glide,
    send: Glide,
    count: u32,
}

copies!(
    Reverb: sr, space, wanted, shape, fade, pre, smear, bloom, lines, inner, damp, drift, turn, drift_from, held,
    nothing_to_hold, glow, gains, low_cut, octave, last, pre_ms, size, decay, tone, low, depth, shimmer, hold, mix,
    send, count,
);

const STEP: u32 = 32;

impl Reverb {
    pub fn new(sr: f32, s: &Settings) -> Self {
        let ms = sr / 1000.0;
        let slow = sr / STEP as f32;
        let mut r = Self {
            sr,
            space: s.space,
            wanted: s.space,
            shape: s.space.shape(),
            fade: Glide::new(1.0, 12.0, sr),
            pre: std::array::from_fn(|_| Line::new(MAX_PRE_MS * ms + 4.0)),
            smear: SMEAR.map(|side| side.map(|t| Smear::new(t, 1.0, 0.62, sr))),
            bloom: BLOOM.map(|side| side.map(|t| Smear::new(t, 1.0, 0.68, sr))),
            lines: LINES.map(|t| Line::new((t * MAX_SCALE + DRIFT_MS * 1.6) * ms + 4.0)),
            inner: INNER.map(|t| Smear::new(t, MAX_SCALE, 0.5, sr)),
            damp: [Soften::default(); N],
            drift: std::array::from_fn(|i| (i as f32 * TAU / N as f32).sin_cos()),
            // Each line drifts at its own pace, around one turn in two seconds.
            turn: std::array::from_fn(|i| {
                let (s, c) = (TAU * (0.43 + 0.047 * i as f32) / slow).sin_cos();
                (c, s)
            }),
            drift_from: [0.0; N],
            held: false,
            nothing_to_hold: s.hold,
            glow: 0.0,
            gains: [0.0; N],
            low_cut: [Biquad::default(); 2],
            octave: OctaveUp::new(sr),
            last: 0.0,
            pre_ms: Glide::new(s.pre_ms.clamp(0.0, MAX_PRE_MS), 120.0, sr),
            size: Glide::new(s.size, 150.0, sr),
            decay: Glide::new(s.decay_s.max(0.1), 50.0, slow),
            tone: Glide::new(s.tone_hz, 50.0, slow),
            low: Glide::new(s.low_cut_hz, 50.0, slow),
            depth: Glide::new(s.modulation, 150.0, sr),
            shimmer: Glide::new(s.shimmer, 30.0, sr),
            hold: Glide::new(0.0, 25.0, sr),
            mix: Glide::new(s.reverb_mix, 20.0, sr),
            send: Glide::new(f32::from(u8::from(s.reverb_on)), 20.0, sr),
            count: 0,
        };
        r.set(s);
        r
    }

    pub fn set(&mut self, s: &Settings) {
        self.wanted = s.space;
        self.pre_ms.set(s.pre_ms.clamp(0.0, MAX_PRE_MS));
        self.size.set(s.size.clamp(0.0, 1.0));
        self.decay.set(s.decay_s.max(0.1));
        self.tone.set(s.tone_hz);
        self.low.set(s.low_cut_hz.max(10.0));
        self.depth.set(s.modulation.clamp(0.0, 1.0));
        self.shimmer.set(s.shimmer.clamp(0.0, 1.0));
        self.mix.set(s.reverb_mix);
        // Turning it off stops feeding it, so the tail rings out. That lets go
        // of a held tail too.
        self.send.set(f32::from(u8::from(s.reverb_on)));
        self.nothing_to_hold = s.hold && (self.nothing_to_hold || !s.reverb_on);
        self.held = s.hold && s.reverb_on && !self.nothing_to_hold;
        self.hold.set(f32::from(u8::from(self.held)));
    }

    /// Fades the tail out, starts the new space empty, and fades back in.
    fn change_space(&mut self) {
        if self.wanted == self.space {
            self.fade.set(1.0);
            return;
        }
        self.fade.set(0.0);
        if self.fade.now > 1e-3 {
            return;
        }
        self.space = self.wanted;
        self.shape = self.space.shape();
        self.fade.set(1.0);
        self.lines.iter_mut().for_each(Line::clear);
        self.inner.iter_mut().for_each(|s| s.line.clear());
        self.smear.iter_mut().flatten().for_each(|s| s.line.clear());
        self.bloom.iter_mut().flatten().for_each(|s| s.line.clear());
        self.damp = [Soften::default(); N];
        self.octave.clear();
        self.last = 0.0;
        // Otherwise a held empty tail would keep the new space silent.
        self.nothing_to_hold = true;
        self.held = false;
        self.hold.set(0.0);
    }

    fn slow_step(&mut self) {
        self.change_space();
        let scale = self.scale();
        let decay = self.decay.next();
        let tone = self.tone.next();
        for i in 0..N {
            // Level after one trip, so that the tail falls 60 dB in `decay` seconds.
            let trip = (LINES[i] + INNER[i]) * scale / 1000.0;
            self.gains[i] = 10f32.powf(-3.0 * trip / decay);
            self.damp[i].set(tone, self.sr);
        }
        // The octave piles up in long tails and short lines. Ease off there, so
        // that it always dies away.
        let laps = decay / (0.11 * scale);
        self.glow = GLOW * (137.0 / laps).sqrt().min(1.0);
        let low = self.low.next();
        self.low_cut.iter_mut().for_each(|f| f.high_pass(low, 0.707, self.sr));
        self.drift_from = self.drift.map(|d| d.0);
        // A held tail keeps its line lengths; moving them would wear it down.
        if self.held {
            return;
        }
        for (d, (c, s)) in self.drift.iter_mut().zip(self.turn) {
            *d = (d.0 * c + d.1 * s, d.1 * c - d.0 * s);
            // Undo rounding error so the drift neither grows nor dies out.
            let fix = 1.5 - 0.5 * (d.0 * d.0 + d.1 * d.1);
            *d = (d.0 * fix, d.1 * fix);
        }
    }

    fn scale(&self) -> f32 {
        let (small, large) = self.shape.scale;
        small + (large - small) * self.size.now
    }

    pub fn process(&mut self, l: f32, r: f32) -> (f32, f32) {
        if self.count == 0 {
            self.slow_step();
            self.count = STEP;
        }
        self.count -= 1;
        if !self.held {
            self.size.next();
            self.depth.next();
        }
        let scale = self.scale();
        let ms = self.sr / 1000.0;

        let hold = self.hold.next();
        let send = self.send.next() * (1.0 - hold);
        let shimmer = self.shimmer.next();
        // Only runs when it can be heard.
        let glow = if shimmer > 1e-3 {
            // tanh keeps the shimmer loop from ever running away.
            (self.octave.process(self.last) * shimmer * self.glow).tanh() * (1.0 - hold)
        } else {
            0.0
        };
        let pre = self.pre_ms.next() * ms;
        let mut feed = [l, r];
        let mut early = [0.0; 2];
        for side in 0..2 {
            self.pre[side].write(feed[side] * send);
            let mut x = self.low_cut[side].process(self.pre[side].read(pre) + glow);
            for s in &mut self.smear[side] {
                x = s.process(x);
            }
            early[side] = x * self.shape.early;
            if self.space == Space::Cloud {
                for s in &mut self.bloom[side] {
                    x = s.process(x);
                }
            }
            feed[side] = x;
        }

        let depth = self.depth.now * self.depth.now * DRIFT_MS * self.shape.drift;
        let mut v = [0.0; N];
        let mut sum = 0.0;
        for i in 0..N {
            // Ramp the drift across the step instead of jumping.
            let back = (LINES[i] * scale + depth * (1.0 + self.drift_now(i))) * ms;
            // Held, the lines settle on whole samples and nothing is taken away,
            // so the tail can go round for ever.
            let settle = |x: f32| x + (x.round() - x) * hold;
            let x = self.lines[i].read_clean(settle(back) - 1.0);
            let x = self.inner[i].at(x, settle(self.inner[i].len * scale));
            let soft = self.damp[i].process(x) * self.gains[i];
            v[i] = soft + (x - soft) * hold;
            sum += v[i];
        }
        // Householder mix: every line feeds every other, and no energy is added.
        let share = sum * 2.0 / N as f32;
        for i in 0..N {
            self.lines[i].write(v[i] - share + feed[i % 2] * 0.5);
        }
        let level = self.shape.level * self.fade.next();
        let wet_l = (v[0] - v[2] + v[4] - v[6] + early[0]) * level;
        let wet_r = (v[1] - v[3] + v[5] - v[7] + early[1]) * level;
        self.last = (wet_l + wet_r) * 0.7;

        // The guitar stays at full level until half way, then fades.
        let mix = self.mix.next();
        let dry = (2.0 - 2.0 * mix).min(1.0);
        let wet = (2.0 * mix).min(1.0);
        (l * dry + wet_l * wet, r * dry + wet_r * wet)
    }

    fn drift_now(&self, i: usize) -> f32 {
        let t = (STEP - self.count) as f32 / STEP as f32;
        self.drift_from[i] + (self.drift[i].0 - self.drift_from[i]) * t
    }
}
