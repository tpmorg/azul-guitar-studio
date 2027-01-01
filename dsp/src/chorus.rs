//! Chorus, modelled on how the first Boss choruses work (the CE-1 of 1976 and
//! the CE-2 of 1979). Independent code, not a circuit simulation.
//!
//! Those pedals pass the guitar through a "bucket brigade" chip: a row of 1024
//! tiny capacitors that hand the signal along like buckets of water. That makes
//! a delay of about 5 ms. A slow triangle wave speeds the chip up and slows it
//! down, which bends the pitch of the delayed copy up and down very slightly.
//! Mixed evenly with the straight guitar, it sounds like two players.
//!
//! The chip is noisy, so the pedal boosts treble before it and cuts the same
//! amount after it. The boosted treble also pushes the chip a little harder,
//! which rounds off hard picking. Steep filters at 6.6 kHz on both sides give
//! the delayed copy its warm, dark tone.

use crate::filter::{Biquad, Tilt};
use crate::{Glide, Settings, copies};

/// Published measurements of the CE-2 put the delay at about 4.65 ms, sweeping
/// from roughly 3.6 to 6 ms at full depth.
const CENTRE_MS: f32 = 4.65;
const SWEEP: f32 = 0.26;
/// Corners of the treble boost and matching cut, in Hz.
const EMPHASIS: (f32, f32) = (410.0, 2341.0);
const ROLL_OFF: f32 = 6600.0;
/// How hard the signal drives the chip. Higher is dirtier.
const DRIVE: f32 = 0.35;

pub struct Chorus {
    sr: f32,
    buf: Vec<f32>,
    pos: usize,
    boost: Tilt,
    cut: Tilt,
    // One pair before the chip and one after.
    steep: [Biquad; 2],
    gentle: [Tilt; 2],
    phase: f32,
    lfo: Glide,
    rate: Glide,
    depth: Glide,
    mix: Glide,
    width: Glide,
    on: Glide,
}

copies!(Chorus: sr, buf, pos, boost, cut, steep, gentle, phase, lfo, rate, depth, mix, width, on);

impl Chorus {
    pub fn new(sr: f32, s: &Settings) -> Self {
        let longest = CENTRE_MS * SWEEP.exp() * sr / 1000.0;
        let mut steep = [Biquad::default(); 2];
        steep.iter_mut().for_each(|f| f.low_pass(ROLL_OFF, 0.9, sr));
        let glide = |v| Glide::new(v, 30.0, sr);
        Self {
            sr,
            buf: vec![0.0; (longest as usize + 8).next_power_of_two()],
            pos: 0,
            boost: Tilt::new(EMPHASIS.0, EMPHASIS.1, sr),
            cut: Tilt::new(EMPHASIS.1, EMPHASIS.0, sr),
            steep,
            gentle: [Tilt::low_pass(ROLL_OFF, sr); 2],
            phase: 0.0,
            // Rounds the triangle's corners, as the pedal's own circuit does.
            lfo: Glide::new(0.0, 8.0, sr),
            rate: glide(s.chorus_hz),
            depth: glide(s.chorus_depth),
            mix: glide(s.chorus_mix),
            width: glide(s.chorus_width),
            on: glide(f32::from(u8::from(s.chorus_on))),
        }
    }

    pub fn set(&mut self, s: &Settings) {
        self.rate.set(s.chorus_hz.clamp(0.05, 12.0));
        self.depth.set(s.chorus_depth.clamp(0.0, 1.0));
        self.mix.set(s.chorus_mix.clamp(0.0, 1.0));
        self.width.set(s.chorus_width.clamp(0.0, 1.0));
        self.on.set(f32::from(u8::from(s.chorus_on)));
    }

    /// Reads `back` samples into the past along a smooth curve through the four
    /// nearest samples. A straight line would dull the treble as it sweeps.
    fn read(&self, back: f32) -> f32 {
        let whole = back as usize;
        let t = back - whole as f32;
        let at = |n: usize| self.buf[self.pos.wrapping_sub(n) & (self.buf.len() - 1)];
        let (a, b, c, d) = (at(whole - 1), at(whole), at(whole + 1), at(whole + 2));
        let slope = (c - a) * 0.5;
        let bend = a - 2.5 * b + 2.0 * c - 0.5 * d;
        let twist = 0.5 * (d - a) + 1.5 * (b - c);
        ((twist * t + bend) * t + slope) * t + b
    }

    pub fn process(&mut self, x: f32) -> (f32, f32) {
        // Into the chip.
        let y = self.gentle[0].process(self.steep[0].process(self.boost.process(x)));
        let y = (y * DRIVE).tanh() / DRIVE;
        self.pos = (self.pos + 1) & (self.buf.len() - 1);
        self.buf[self.pos] = y;

        self.phase = (self.phase + self.rate.next() / self.sr).fract();
        self.lfo.set(4.0 * (self.phase - 0.5).abs() - 1.0);
        let bend = self.lfo.next() * self.depth.next() * SWEEP;
        let back = CENTRE_MS * bend.exp() * self.sr / 1000.0;

        // Out of the chip.
        let y = self.read(back);
        let wet = self.cut.process(self.gentle[1].process(self.steep[1].process(y)));

        // Mix at 50% is the pedal: equal parts. Width goes from the CE-2's one
        // output to the CE-1's stereo pair, guitar on one side, copy on the other.
        let on = self.on.next();
        let amount = self.mix.next();
        let dry = x * (2.0 - 2.0 * amount).min(1.0);
        let wet = wet * (2.0 * amount).min(1.0);
        let shared = 1.0 - self.width.next();
        // Two similar signals add up louder, so ease the level back to match.
        let level = 1.0 / (1.0 + shared * shared).sqrt();
        let l = (dry + wet * shared) * level;
        let r = (dry * shared + wet) * level;
        (x + (l - x) * on, x + (r - x) * on)
    }
}
