//! Hears which single note the guitar is playing.
//!
//! A steady note repeats itself. We slide a copy of the last few hundredths of
//! a second over itself and look for the smallest shift where the two line up:
//! that shift is one cycle of the string, and so its pitch. How well they line
//! up tells us whether it is one clear note or several at once.

use crate::filter::Biquad;

const LOWEST: f32 = 75.0;
const HIGHEST: f32 = 1400.0;
/// Pitch is measured on a slowed-down copy of the signal, at about this rate.
const RATE: f32 = 12_000.0;
/// Measure again after this many slowed-down samples, about every 2.7 ms.
const HOP: usize = 32;
/// Shortest stretch to compare, so high notes aren't judged on a sliver.
const SHORTEST: usize = 72;
/// How alike the two copies must be (1 is identical) to start and to keep a note.
const START: f32 = 0.93;
const KEEP: f32 = 0.89;
/// Two notes a fifth apart also repeat together, but at a pitch nobody played.
/// At least this share of the sound must be at the pitch itself.
const ROOT: f32 = 0.004;
/// Quieter than this, about -54 dB, is not a note.
const FLOOR: f32 = 0.002;

pub struct Follower {
    rate: f32,
    every: usize,
    count: usize,
    fresh: usize,
    clean: [Biquad; 3],
    // Newest sample last. Always the same length.
    past: Vec<f32>,
    alike: Vec<f32>,
    longest: usize,
    candidate: f32,
    agreed: u32,
    misses: u32,
    hz: f32,
    sounding: bool,
}

impl Follower {
    pub fn new(sr: f32) -> Self {
        let every = ((sr / RATE).round() as usize).max(1);
        let rate = sr / every as f32;
        let longest = (rate / LOWEST) as usize + 2;
        let mut clean = [Biquad::default(); 3];
        clean[0].high_pass(65.0, 0.707, sr);
        clean[1].low_pass(1800.0, 0.6, sr);
        clean[2].low_pass(1800.0, 0.6, sr);
        Self {
            rate,
            every,
            count: 0,
            fresh: 0,
            clean,
            past: vec![0.0; 2 * longest + HOP],
            alike: vec![0.0; longest + 1],
            longest,
            candidate: 0.0,
            agreed: 0,
            misses: 0,
            hz: 220.0,
            sounding: false,
        }
    }

    /// The note's pitch in Hz, or None when there is no single clear note.
    pub fn process(&mut self, x: f32) -> Option<f32> {
        let y = self.clean.iter_mut().fold(x, |x, f| f.process(x));
        self.count += 1;
        if self.count == self.every {
            self.count = 0;
            // Fill the end of the window, then slide it along once per hop.
            let end = self.past.len() - HOP + self.fresh;
            self.past[end] = y;
            self.fresh += 1;
            if self.fresh == HOP {
                self.fresh = 0;
                self.listen();
                self.past.copy_within(HOP.., 0);
            }
        }
        self.sounding.then_some(self.hz)
    }

    fn listen(&mut self) {
        let heard = self.measure();
        let need = if self.sounding { KEEP } else { START };
        let Some((hz, _)) = heard.filter(|h| h.1 > need) else {
            self.agreed = 0;
            self.misses += 1;
            // Ride over the scrape of a pick, and the join between two notes.
            if self.misses > 13 {
                self.sounding = false;
            }
            return;
        };
        self.misses = 0;
        let near = |a: f32, b: f32| (a / b).log2().abs() < 0.06;
        self.agreed = if near(hz, self.candidate) { self.agreed + 1 } else { 0 };
        self.candidate = hz;
        // Bends and vibrato follow at once. A leap must be heard three times.
        if (self.sounding && near(hz, self.hz)) || self.agreed >= 2 {
            self.hz = hz;
            self.sounding = true;
        }
    }

    /// Pitch, and how clear it is from 0 to 1.
    fn measure(&mut self) -> Option<(f32, f32)> {
        let x = &self.past;
        let n = x.len();
        let recent = &x[n - self.longest..];
        if recent.iter().map(|v| v * v).sum::<f32>() / (recent.len() as f32) < FLOOR * FLOOR {
            return None;
        }
        let shortest = (self.rate / HIGHEST) as usize - 1;
        for shift in shortest..=self.longest {
            let len = shift.max(SHORTEST);
            let (mut both, mut each) = (0.0, 1e-12);
            for (a, b) in x[n - len..].iter().zip(&x[n - len - shift..n - shift]) {
                both += a * b;
                each += a * a + b * b;
            }
            self.alike[shift] = 2.0 * both / each;
        }
        let a = &self.alike;
        let is_peak = |s: usize| a[s] > 0.0 && a[s] >= a[s - 1] && a[s] > a[s + 1];
        let peaks = || (shortest + 1..self.longest).filter(|s| is_peak(*s));
        let best = peaks().map(|s| a[s]).fold(0.0, f32::max);
        // Two or three cycles line up as well as one does, so take the first.
        let first = peaks().find(|s| a[*s] > best * 0.93)?;
        // Place and height of a peak that falls between samples.
        let summit = |s: usize| {
            let (l, m, r) = (a[s - 1], a[s], a[s + 1]);
            let bend = l - 2.0 * m + r;
            let off = if bend < 0.0 { (0.5 * (l - r) / bend).clamp(-1.0, 1.0) } else { 0.0 };
            (s as f32 + off, m - 0.25 * (l - r) * off)
        };
        let (mut cycle, mut clear) = summit(first);
        // Then check two to four cycles apart. That measures the pitch more
        // finely, and two notes at once stop lining up.
        for k in 2..=4 {
            let s = (cycle * k as f32).round() as usize;
            if s + 1 >= self.longest {
                break;
            }
            let s = if a[s - 1] > a[s] { s - 1 } else if a[s + 1] > a[s] { s + 1 } else { s };
            let (place, height) = summit(s.min(self.longest - 1));
            clear = clear.min(height);
            cycle = place / k as f32;
        }
        // Add up two whole cycles against a pure tone, to see how much is there.
        let len = ((2.0 * cycle).round() as usize).min(n);
        let step = std::f32::consts::TAU / cycle;
        let (mut re, mut im, mut all) = (0.0, 0.0, 1e-12);
        for (i, v) in x[n - len..].iter().enumerate() {
            let (sin, cos) = (i as f32 * step).sin_cos();
            re += v * cos;
            im += v * sin;
            all += v * v;
        }
        let root = 2.0 * (re * re + im * im) / (len as f32 * all);
        (root > ROOT).then(|| (self.rate / cycle, clear.min(1.0)))
    }
}
