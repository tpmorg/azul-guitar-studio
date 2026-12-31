//! A quiet, whistle-like glow made out of the guitar's own sound.
//!
//! Nothing here decides which note is playing, so there is nothing to trigger
//! late or get wrong. The guitar is split into narrow bands, one per semitone.
//! What each band hears is close to one pure tone, and it is turned an octave
//! up by doubling how fast it spins. Then three things make it less like a
//! plucked string: overtones are held back, the pick is softened into a swell,
//! and a little breath is mixed in, which lands on the pitch by itself.
//!
//! Bends, vibrato, slides, chords and fading strings all carry straight over.

use crate::filter::Biquad;
use crate::{Glide, Settings};
use std::f32::consts::TAU;

/// Lowest band, just under the low E string.
const LOWEST: f32 = 77.78;
const BANDS: usize = 54;
/// How strongly a band is held back by sound an octave, a twelfth and two
/// octaves below it. That sound would have overtones here.
const HOLD_BACK: f32 = 1.6;
/// The bands run at about this rate. Nothing in here is above 3.5 kHz, so
/// running them more often would only cost power.
const RATE: f32 = 12_000.0;
const BREATH: f32 = 0.22;
/// Far below hearing. Keeps the numbers from shrinking so far that the
/// processor slows down.
const TINY: f32 = 1e-12;
/// Blend is squared, so the quiet part of the knob has the finest control.
const LOUDEST: f32 = 1.6;

#[derive(Clone, Copy, Default)]
struct C {
    re: f32,
    im: f32,
}

impl C {
    fn times(self, o: C) -> C {
        C { re: self.re * o.re - self.im * o.im, im: self.re * o.im + self.im * o.re }
    }
    fn conj(self) -> C {
        C { re: self.re, im: -self.im }
    }
    fn size2(self) -> f32 {
        self.re * self.re + self.im * self.im
    }
}

/// Two identical resonators in a row, tuned to one semitone.
#[derive(Clone, Copy, Default)]
struct Band {
    spin: C,
    keep: f32,
    /// Turns the pitch error, in radians per sample, into bandwidths.
    per_width: f32,
    /// And into semitones.
    per_step: f32,
    tilt: f32,
    a: C,
    b: C,
    size: f32,
    level: f32,
}

pub struct Whistle {
    every: usize,
    count: usize,
    before: [Biquad; 2],
    after: [Biquad; 2],
    // The last two results, to draw a line between.
    from: f32,
    to: f32,
    bands: [Band; BANDS],
    up: f32,
    down: f32,
    follow: f32,
    loud: f32,
    seed: u32,
    breath: [[f32; 2]; 2],
    breath_k: f32,
    breath_gain: f32,
    on: Glide,
    blend: Glide,
}

impl Whistle {
    pub fn new(full: f32, s: &Settings) -> Self {
        let every = ((full / RATE).round() as usize).max(1);
        let sr = full / every as f32;
        let (mut before, mut after) = ([Biquad::default(); 2], [Biquad::default(); 2]);
        for (n, q) in [0.54, 1.31].into_iter().enumerate() {
            before[n].low_pass(2800.0, q, full);
            after[n].low_pass(4000.0, q, full);
        }
        let coef = |ms: f32| 1.0 - (-1000.0 / (ms * sr)).exp();
        let mut bands = [Band::default(); BANDS];
        for (n, b) in bands.iter_mut().enumerate() {
            let hz = LOWEST * (n as f32 / 12.0).exp2();
            // Low bands are narrower, to keep low notes apart.
            let width = 4.0 + 0.024 * hz;
            let (im, re) = (TAU * hz / sr).sin_cos();
            b.keep = (-TAU * width / sr).exp();
            b.spin = C { re, im };
            b.per_width = sr / (TAU * width);
            b.per_step = sr / (TAU * hz * 0.0578);
            b.tilt = (300.0 / hz).powf(0.35).min(1.2);
        }
        let breath_k = 1.0 - (-TAU * 45.0 / sr).exp();
        Self {
            every,
            count: 0,
            before,
            after,
            from: 0.0,
            to: 0.0,
            bands,
            up: coef(22.0),
            down: coef(110.0),
            follow: coef(60.0),
            loud: 0.0,
            seed: 1,
            breath: [[0.0; 2]; 2],
            breath_k,
            // Noise loses level as it is slowed down; bring it back to about 1.
            breath_gain: 2.4 / breath_k.sqrt(),
            on: Glide::new(f32::from(u8::from(s.whistle_on)), 30.0, full),
            blend: Glide::new(s.whistle_blend, 30.0, full),
        }
    }

    pub fn set(&mut self, s: &Settings) {
        self.on.set(f32::from(u8::from(s.whistle_on)));
        self.blend.set(s.whistle_blend.clamp(0.0, 1.0));
    }

    fn noise(&mut self, which: usize) -> f32 {
        self.seed = self.seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let x = self.seed as f32 / u32::MAX as f32 * 2.0 - 1.0;
        let n = &mut self.breath[which];
        n[0] += (x - n[0]) * self.breath_k;
        n[1] += (n[0] - n[1]) * self.breath_k;
        n[1] * self.breath_gain
    }

    /// Takes the plain guitar and returns only the whistle.
    pub fn process(&mut self, guitar: f32) -> f32 {
        let on = self.on.next();
        let blend = self.blend.next();
        if on < 1e-4 {
            return 0.0;
        }
        let x = self.before.iter_mut().fold(guitar + TINY, |x, f| f.process(x));
        self.count += 1;
        if self.count >= self.every {
            self.count = 0;
            self.from = self.to;
            self.to = self.sing(x);
        }
        let t = self.count as f32 / self.every as f32;
        let y = self.from + (self.to - self.from) * t;
        let y = self.after.iter_mut().fold(y + TINY, |y, f| f.process(y));
        y * blend * blend * LOUDEST * on
    }

    fn sing(&mut self, guitar: f32) -> f32 {
        // Breath is a slow random wobble. Laid over a tone, it becomes a narrow
        // hiss around that tone.
        let air = C { re: 1.0 + BREATH * self.noise(0), im: BREATH * self.noise(1) };

        let keep_awake = (self.seed as f32 / u32::MAX as f32 - 0.5) * TINY;
        let mut sizes = [0.0f32; BANDS + 24];
        let mut sum = 0.0;
        for n in 0..BANDS {
            let b = &mut self.bands[n];
            let before = b.b.times(b.spin);
            let gain = 1.0 - b.keep;
            let a = b.a.times(b.spin);
            b.a = C { re: a.re * b.keep + (guitar + keep_awake) * 2.0 * gain, im: a.im * b.keep };
            b.b = C { re: before.re * b.keep + b.a.re * gain, im: before.im * b.keep + b.a.im * gain };
            let power = b.b.size2();

            let mut size = TINY;
            let mut turn = C::default();
            if power > 1e-12 {
                // How far the tone is from the middle of the band, from how much
                // further it turned than the band itself does.
                let off = b.b.times(before.conj()).im / before.size2().max(1e-14);
                let share = (1.0 - (off * b.per_step).abs()).max(0.0);
                // Undo what the two resonators did to a tone that far off, so
                // that neighbouring bands agree and add up to one clean tone.
                let step = C { re: 1.0, im: (off * b.per_width).clamp(-1.5, 1.5) };
                let z = b.b.times(step).times(step);
                let p = z.size2().max(1e-14);
                size = p.sqrt() * share + TINY;
                // Squaring doubles the angle: one octave up.
                turn = C { re: (z.re * z.re - z.im * z.im) / p, im: 2.0 * z.re * z.im / p };
            }
            b.size += (size - b.size) * self.up;
            sizes[n + 24] = b.size;

            // Neighbours count too, because a real overtone is never quite in place.
            let near = |back: usize| {
                let m = n + 24 - back;
                sizes[m].max(sizes[m + 1]).max(sizes[m.saturating_sub(1)])
            };
            let below = near(12) + 0.7 * near(19) + 0.5 * near(24);
            let target = b.size * b.size / (b.size + HOLD_BACK * below + 1e-9) + TINY;
            b.level += (target - b.level) * if target > b.level { self.up } else { self.down };
            let v = turn.times(air).re;
            sum += v * b.level * b.tilt;
        }
        // Even out loud and quiet playing somewhat, so it hangs on a bit longer
        // than the string does.
        let total: f32 = self.bands.iter().map(|b| b.level).sum();
        self.loud += (total - self.loud) * self.follow;
        let lift = (0.12 / (self.loud + 0.01)).powf(0.45).min(3.0);
        sum * lift
    }
}
