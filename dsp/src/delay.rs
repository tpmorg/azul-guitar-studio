//! Echo. Each repeat is a little darker than the last, like a tape or analog
//! pedal, and the right side comes slightly later than the left for width.

use crate::filter::Soften;
use crate::{Glide, Settings, copies};

pub const MAX_MS: f32 = 1200.0;
const RIGHT_OFFSET_MS: f32 = 11.0;

/// A loop of memory that can be read at any point in the past.
pub(crate) struct Line {
    buf: Vec<f32>,
    pos: usize,
}

copies!(Line: buf, pos);

impl Line {
    /// `len` is the longest delay in samples that `read` may ask for.
    pub fn new(len: f32) -> Self {
        Self { buf: vec![0.0; (len as usize + 4).next_power_of_two()], pos: 0 }
    }
    pub fn write(&mut self, x: f32) {
        self.pos = (self.pos + 1) & (self.buf.len() - 1);
        self.buf[self.pos] = x;
    }
    /// 0 is the newest sample. Reads between samples when needed.
    pub fn read(&self, back: f32) -> f32 {
        let mask = self.buf.len() - 1;
        let whole = back as usize;
        let part = back - whole as f32;
        let at = |n: usize| self.buf[self.pos.wrapping_sub(n) & mask];
        at(whole) + (at(whole + 1) - at(whole)) * part
    }
    /// Like `read`, but keeps the treble when the point falls between samples.
    /// For sound that goes round many times. `back` must be at least 1.
    pub fn read_clean(&self, back: f32) -> f32 {
        let mask = self.buf.len() - 1;
        let whole = back as usize;
        let t = back - whole as f32;
        let at = |n: usize| self.buf[self.pos.wrapping_sub(n) & mask];
        let (a, b, c, d) = (at(whole - 1), at(whole), at(whole + 1), at(whole + 2));
        let (k1, k2, k3) = ((c - a) * 0.5, a - 2.5 * b + 2.0 * c - 0.5 * d, (d - a) * 0.5 + 1.5 * (b - c));
        ((k3 * t + k2) * t + k1) * t + b
    }
    pub fn clear(&mut self) {
        self.buf.fill(0.0);
    }
}

pub struct Delay {
    sr: f32,
    left: Line,
    right: Line,
    soften: [Soften; 2],
    time: Glide,
    repeats: Glide,
    mix: Glide,
    send: Glide,
}

copies!(Delay: sr, left, right, soften, time, repeats, mix, send);

impl Delay {
    pub fn new(sr: f32, s: &Settings) -> Self {
        let len = (MAX_MS + RIGHT_OFFSET_MS) * sr / 1000.0;
        let mut soften = [Soften::default(); 2];
        soften.iter_mut().for_each(|f| f.set(3800.0, sr));
        let on = f32::from(u8::from(s.delay_on));
        Self {
            sr,
            left: Line::new(len),
            right: Line::new(len),
            soften,
            time: Glide::new(s.delay_ms.clamp(20.0, MAX_MS), 120.0, sr),
            repeats: Glide::new(s.repeats, 20.0, sr),
            mix: Glide::new(s.delay_mix, 20.0, sr),
            send: Glide::new(on, 20.0, sr),
        }
    }

    pub fn set(&mut self, s: &Settings) {
        self.time.set(s.delay_ms.clamp(20.0, MAX_MS));
        self.repeats.set(s.repeats.clamp(0.0, 0.9));
        self.mix.set(s.delay_mix);
        // Turning it off stops feeding it, so the last echoes still ring out.
        self.send.set(f32::from(u8::from(s.delay_on)));
    }

    pub fn process(&mut self, in_l: f32, in_r: f32) -> (f32, f32) {
        let ms = self.sr / 1000.0;
        let t = self.time.next();
        // `- 1.0` because the read happens before this sample is written.
        let l = self.left.read(t * ms - 1.0);
        let r = self.right.read((t + RIGHT_OFFSET_MS) * ms - 1.0);
        let fb = self.repeats.next();
        let send = self.send.next();
        self.left.write(in_l * send + self.soften[0].process(l) * fb);
        self.right.write(in_r * send + self.soften[1].process(r) * fb);
        let mix = self.mix.next();
        (in_l + l * mix, in_r + r * mix)
    }
}
