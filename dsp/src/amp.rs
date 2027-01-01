//! The acoustic amp.
//!
//! A pickup under the saddle hears the strings but not the wooden box, so it
//! sounds bright and a bit plasticky. The Body knob does two things about it:
//! it turns down the harsh "quack" area, and it adds a set of small resonances
//! tuned like the air and top of an acoustic guitar. After that come normal
//! bass, mid and treble controls.

use crate::filter::Biquad;
use crate::{Glide, Settings};

/// (frequency in Hz, sharpness, level). The lowest is the air in the box, the
/// next few are the top and back, the rest add woody detail. These are typical
/// textbook-style values, not measurements of a real guitar: tune by ear.
const BODY: [(f32, f32, f32); 12] = [
    (102.0, 9.0, 0.90),
    (198.0, 11.0, 0.80),
    (228.0, 13.0, -0.45),
    (385.0, 14.0, 0.50),
    (440.0, 16.0, -0.35),
    (560.0, 16.0, 0.35),
    (690.0, 18.0, -0.30),
    (880.0, 18.0, 0.28),
    (1120.0, 20.0, -0.22),
    (1480.0, 20.0, 0.18),
    (2050.0, 20.0, -0.14),
    (2900.0, 20.0, 0.10),
];

/// Tone changes are recalculated at most this often, in samples.
const STEP: u32 = 32;

#[derive(Clone)]
pub struct Amp {
    sr: f32,
    rumble: Biquad,
    quack: Biquad,
    body: [Biquad; BODY.len()],
    eq: [Biquad; 3],
    on: Glide,
    // body, bass, mid, treble
    knobs: [Glide; 4],
    loaded: [f32; 4],
    count: u32,
}

impl Amp {
    pub fn new(sr: f32, s: &Settings) -> Self {
        let mut rumble = Biquad::default();
        rumble.high_pass(55.0, 0.707, sr);
        let mut body = [Biquad::default(); BODY.len()];
        for (f, (freq, q, _)) in body.iter_mut().zip(BODY) {
            f.band_pass(freq, q, sr);
        }
        let glide = |v| Glide::new(v, 30.0, sr / STEP as f32);
        let mut amp = Self {
            sr,
            rumble,
            quack: Biquad::default(),
            body,
            eq: [Biquad::default(); 3],
            on: Glide::new(f32::from(u8::from(s.amp_on)), 20.0, sr),
            knobs: [glide(s.body), glide(s.bass_db), glide(s.mid_db), glide(s.treble_db)],
            loaded: [f32::NAN; 4],
            count: 0,
        };
        amp.load_filters();
        amp
    }

    pub fn set(&mut self, s: &Settings) {
        self.on.set(f32::from(u8::from(s.amp_on)));
        for (k, v) in self.knobs.iter_mut().zip([s.body, s.bass_db, s.mid_db, s.treble_db]) {
            k.set(v);
        }
    }

    fn load_filters(&mut self) {
        let v = self.knobs.each_mut().map(Glide::next);
        // NaN on the first call makes this true.
        if v.iter().zip(self.loaded).all(|(a, b)| (a - b).abs() < 1e-4) {
            return;
        }
        self.quack.peak(2300.0, 0.7, -7.0 * v[0], self.sr);
        self.eq[0].shelf(1.0, 160.0, v[1], self.sr);
        self.eq[1].peak(750.0, 0.7, v[2], self.sr);
        self.eq[2].shelf(-1.0, 3500.0, v[3], self.sr);
        self.loaded = v;
    }

    pub fn process(&mut self, dry: f32) -> f32 {
        if self.count == 0 {
            self.load_filters();
            self.count = STEP;
        }
        self.count -= 1;

        let x = self.quack.process(self.rumble.process(dry));
        let mut wood = 0.0;
        for (f, (_, _, level)) in self.body.iter_mut().zip(BODY) {
            wood += f.process(x) * level;
        }
        let mut y = x + wood * self.loaded[0] * 1.2;
        for f in &mut self.eq {
            y = f.process(y);
        }
        dry + (y - dry) * self.on.next()
    }
}
