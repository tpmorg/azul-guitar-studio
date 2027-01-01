//! A soft, flute-like synth tone behind the guitar, driven by the guitar's own
//! sound the way a synth pedal is.
//!
//! Nothing here decides which note is playing, so there is nothing to trigger.
//! The guitar is split into narrow bands, one per semitone. Each band has its
//! own pure tone that never stops or restarts: it leans towards what the band
//! hears, an octave up, and swells and fades with it. When the string goes
//! quiet or the band only hears noise, the tone holds its pitch and fades.
//!
//! Bends, vibrato, slides, chords and ringing strings all carry straight over.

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
/// Band width in Hz: a fixed part, plus a share of the band's pitch. Wider
/// reacts sooner, but notes a step apart start to blur.
const WIDTH: (f32, f32) = (6.0, 0.036);
/// How soon, in ms, a band believes a new note, and how soon it doubts one.
const BELIEVE: f32 = 5.0;
const DOUBT: f32 = 35.0;
const BREATH: f32 = 0.03;
/// Far below hearing. Keeps the numbers from shrinking so far that the
/// processor slows down.
const TINY: f32 = 1e-12;
/// Blend is squared, so the quiet part of the knob has the finest control.
const LOUDEST: f32 = 1.6;

/// A point on a turning wheel (a complex number).
#[derive(Clone, Copy, Default)]
pub(crate) struct C {
    pub re: f32,
    pub im: f32,
}

impl C {
    pub fn times(self, o: C) -> C {
        C { re: self.re * o.re - self.im * o.im, im: self.re * o.im + self.im * o.re }
    }
    pub fn conj(self) -> C {
        C { re: self.re, im: -self.im }
    }
    pub fn size2(self) -> f32 {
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
    /// The band's own tone, how far off centre it is, and how well it agrees
    /// with what the band hears, from 0 (noise) to 1 (a steady note).
    tone: C,
    off: f32,
    agree: f32,
    size: f32,
    rise: f32,
    level: f32,
}

#[derive(Clone)]
pub struct Synth {
    every: usize,
    count: usize,
    before: [Biquad; 2],
    after: [Biquad; 2],
    // The last two results, to draw a line between.
    from: f32,
    to: f32,
    bands: [Band; BANDS],
    sr: f32,
    quick: f32,
    lean: f32,
    steady: f32,
    waver: f32,
    up: f32,
    down: f32,
    ease: [f32; 2],
    loud: f32,
    seed: u32,
    breath: [[f32; 2]; 2],
    breath_k: f32,
    breath_gain: f32,
    on: Glide,
    blend: Glide,
}

impl Synth {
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
            let width = WIDTH.0 + WIDTH.1 * hz;
            let (im, re) = (TAU * hz / sr).sin_cos();
            b.keep = (-TAU * width / sr).exp();
            b.spin = C { re, im };
            b.tone.re = 1.0;
            b.per_width = sr / (TAU * width);
            b.per_step = sr / (TAU * hz * 0.0578);
            b.tilt = (300.0 / hz).powf(0.35).min(1.2);
        }
        let breath_k = 1.0 - (-TAU * 45.0 / sr).exp();
        let mut it = Self {
            every,
            count: 0,
            before,
            after,
            from: 0.0,
            to: 0.0,
            bands,
            sr,
            quick: coef(3.0),
            lean: coef(20.0),
            steady: coef(BELIEVE),
            waver: coef(DOUBT),
            up: 0.0,
            down: 0.0,
            ease: [coef(60.0), coef(500.0)],
            loud: 0.0,
            seed: 1,
            breath: [[0.0; 2]; 2],
            breath_k,
            // Noise loses level as it is slowed down; bring it back to about 1.
            breath_gain: 2.4 / breath_k.sqrt(),
            on: Glide::new(f32::from(u8::from(s.synth_on)), 30.0, full),
            blend: Glide::new(s.synth_blend, 30.0, full),
        };
        it.set(s);
        it
    }

    pub fn set(&mut self, s: &Settings) {
        self.on.set(f32::from(u8::from(s.synth_on)));
        self.blend.set(s.synth_blend.clamp(0.0, 1.0));
        // The rise goes from 3 ms to half a second. The fade never gets as short.
        let swell = s.synth_swell.clamp(0.0, 1.0);
        let ms = 3.0 * 160f32.powf(swell);
        let fade = 110.0 * 11f32.powf(swell);
        self.up = 1.0 - (-1000.0 / (ms * self.sr)).exp();
        self.down = 1.0 - (-1000.0 / (fade * self.sr)).exp();
    }

    fn noise(&mut self, which: usize) -> f32 {
        self.seed = self.seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let x = self.seed as f32 / u32::MAX as f32 * 2.0 - 1.0;
        let n = &mut self.breath[which];
        n[0] += (x - n[0]) * self.breath_k;
        n[1] += (n[0] - n[1]) * self.breath_k;
        n[1] * self.breath_gain
    }

    /// Takes the plain guitar and returns only the synth tone.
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
            let (mut turn, mut off) = (C::default(), 0.0);
            if power > 1e-12 {
                // How far the tone is from the middle of the band, from how much
                // further it turned than the band itself does.
                off = b.b.times(before.conj()).im / before.size2().max(1e-14);
                off = off.clamp(-1.5 / b.per_step, 1.5 / b.per_step);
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
            b.size += (size - b.size) * self.quick;
            // Lean towards what is heard, less so when it is faint next to what
            // was there a moment ago, so a dying string can't drag the pitch.
            let sure = (size / (size + b.size)) * 2.0;
            let sure = (sure * sure).min(1.0);
            b.off += (off - b.off) * self.lean * sure;
            let spin = b.spin.times(b.spin).times(C { re: 1.0, im: 2.0 * b.off });
            let t = b.tone.times(spin);
            let fit = t.re * turn.re + t.im * turn.im;
            b.agree += (fit - b.agree) * if fit > b.agree { self.steady } else { self.waver };
            // A tone nobody can hear yet may jump into place.
            let lean = (self.lean * sure * (1.0 + 10.0 * size / (size + 20.0 * b.level))).min(1.0);
            let t = C { re: t.re + (turn.re - t.re) * lean, im: t.im + (turn.im - t.im) * lean };
            let long = t.size2().sqrt().max(0.01);
            b.tone = C { re: t.re / long, im: t.im / long };
            sizes[n + 24] = b.size;

            // Neighbours count too, because a real overtone is never quite in place.
            let near = |back: usize| {
                let m = n + 24 - back;
                sizes[m].max(sizes[m + 1]).max(sizes[m.saturating_sub(1)])
            };
            let below = near(12) + 0.7 * near(19) + 0.5 * near(24);
            let target = b.size * b.size / (b.size + HOLD_BACK * below + 1e-9);
            let target = target * b.agree.max(0.0).powi(2) + TINY;
            let speed = |from: f32, to: f32| if to > from { self.up } else { self.down };
            // Twice over, for a rounder swell.
            b.rise += (target - b.rise) * speed(b.rise, target);
            b.level += (b.rise - b.level) * speed(b.level, b.rise);
            sum += b.tone.times(air).re * b.level * b.tilt;
        }
        // Even out loud and quiet playing somewhat, so it hangs on a bit longer
        // than the string does.
        let total: f32 = self.bands.iter().map(|b| b.level).sum();
        self.loud += (total - self.loud) * self.ease[usize::from(total < self.loud)];
        let lift = (0.12 / (self.loud + 0.01)).powf(0.45).min(3.0);
        sum * lift
    }
}
