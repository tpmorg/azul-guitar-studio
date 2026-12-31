//! Standard two-pole filters (the "RBJ cookbook" formulas).

use std::f32::consts::PI;

#[derive(Clone, Copy, Default)]
pub struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl Biquad {
    fn load(&mut self, b: [f32; 3], a: [f32; 3]) {
        self.b0 = b[0] / a[0];
        self.b1 = b[1] / a[0];
        self.b2 = b[2] / a[0];
        self.a1 = a[1] / a[0];
        self.a2 = a[2] / a[0];
    }

    fn angle(freq: f32, q: f32, sr: f32) -> (f32, f32) {
        let w = 2.0 * PI * (freq / sr).min(0.49);
        (w.cos(), w.sin() / (2.0 * q))
    }

    pub fn high_pass(&mut self, freq: f32, q: f32, sr: f32) {
        let (c, al) = Self::angle(freq, q, sr);
        let k = (1.0 + c) / 2.0;
        self.load([k, -2.0 * k, k], [1.0 + al, -2.0 * c, 1.0 - al]);
    }

    pub fn low_pass(&mut self, freq: f32, q: f32, sr: f32) {
        let (c, al) = Self::angle(freq, q, sr);
        let k = (1.0 - c) / 2.0;
        self.load([k, 2.0 * k, k], [1.0 + al, -2.0 * c, 1.0 - al]);
    }

    /// Rings at `freq`; peak gain is 1.
    pub fn band_pass(&mut self, freq: f32, q: f32, sr: f32) {
        let (c, al) = Self::angle(freq, q, sr);
        self.load([al, 0.0, -al], [1.0 + al, -2.0 * c, 1.0 - al]);
    }

    pub fn peak(&mut self, freq: f32, q: f32, gain_db: f32, sr: f32) {
        let (c, al) = Self::angle(freq, q, sr);
        let a = 10f32.powf(gain_db / 40.0);
        self.load(
            [1.0 + al * a, -2.0 * c, 1.0 - al * a],
            [1.0 + al / a, -2.0 * c, 1.0 - al / a],
        );
    }

    /// `side` is 1.0 for a low shelf and -1.0 for a high shelf.
    pub fn shelf(&mut self, side: f32, freq: f32, gain_db: f32, sr: f32) {
        let (c, al) = Self::angle(freq, 0.707, sr);
        let a = 10f32.powf(gain_db / 40.0);
        let c = c * side;
        let r = 2.0 * a.sqrt() * al;
        self.load(
            [
                a * ((a + 1.0) - (a - 1.0) * c + r),
                side * 2.0 * a * ((a - 1.0) - (a + 1.0) * c),
                a * ((a + 1.0) - (a - 1.0) * c - r),
            ],
            [
                (a + 1.0) + (a - 1.0) * c + r,
                side * -2.0 * ((a - 1.0) + (a + 1.0) * c),
                (a + 1.0) + (a - 1.0) * c - r,
            ],
        );
    }

    pub fn process(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
}

/// One-pole, one-zero filter. Flat below its first corner; above the second it
/// settles at a gain of `to / from`. Swapping the corners undoes it exactly.
#[derive(Clone, Copy)]
pub struct Tilt {
    b0: f32,
    b1: f32,
    a1: f32,
    z: f32,
}

impl Tilt {
    pub fn new(from: f32, to: f32, sr: f32) -> Self {
        let (n, d) = (1.0 / (PI * (from / sr).min(0.49)).tan(), 1.0 / (PI * (to / sr).min(0.49)).tan());
        Self { b0: (1.0 + n) / (1.0 + d), b1: (1.0 - n) / (1.0 + d), a1: (1.0 - d) / (1.0 + d), z: 0.0 }
    }

    pub fn low_pass(freq: f32, sr: f32) -> Self {
        let d = 1.0 / (PI * (freq / sr).min(0.49)).tan();
        Self { b0: 1.0 / (1.0 + d), b1: 1.0 / (1.0 + d), a1: (1.0 - d) / (1.0 + d), z: 0.0 }
    }

    pub fn process(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z;
        self.z = self.b1 * x - self.a1 * y;
        y
    }
}

/// Gentle one-pole low-pass.
#[derive(Clone, Copy, Default)]
pub struct Soften {
    z: f32,
    k: f32,
}

impl Soften {
    pub fn set(&mut self, freq: f32, sr: f32) {
        self.k = 1.0 - (-2.0 * PI * freq / sr).exp();
    }
    pub fn process(&mut self, x: f32) -> f32 {
        self.z += (x - self.z) * self.k;
        self.z
    }
}
