//! The looper: record, loop, and layer on top, worked by one button like a
//! looper pedal.
//!
//! - **Tap** goes round: record, loop, layer, loop, layer and so on.
//! - The first recording waits for the guitar, and starts with the first note.
//! - **Hold** stops, and so does `stop`. A hold begins like any tap, and a loop can't wait to find out
//!   which it is without being late. So the tap acts at once, and if it turns out
//!   to be a hold, what it started is taken back.
//!
//! Loops are recorded after the effects, so changing the tone later doesn't
//! change them. The reverb that is still ringing when a recording ends belongs to
//! the loop too. A second set of effects, a copy of the first made at that
//! moment, plays it out into the start of the loop while the guitar goes on.
//!
//! Every layer keeps its own memory, so undo is exact. All of it is set aside
//! before playing starts. The system only hands over the parts that get used.

use crate::{Effects, Settings};

/// Left and right.
pub type Frame = [f32; 2];

pub const MAX_SECONDS: f32 = 300.0;
pub const MAX_LAYERS: usize = 12;
/// Keeping the button down this long is a hold.
pub const HOLD_SECONDS: f32 = 0.6;
/// Two taps closer than this are a slip, not a loop.
const SHORTEST: f32 = 0.25;
/// A tap can be reported this late and still count from when it happened.
const LATEST: f32 = 0.25;
/// The finger on the string is often a little ahead of the one on the button. So
/// if a note began this shortly before the tap, its start is kept, and comes
/// round at the very end of the loop.
const LEAD: f32 = 0.02;
/// Below this, what was ringing before the tap doesn't matter.
const FAINT: f32 = 0.01;
/// The guitar has started when it gets this loud, or this much louder than the
/// hum and the ringing before it. Above the second level it always has.
const STARTS: (f32, f32) = (0.016, 0.05);
const STANDS_OUT: f32 = 4.0;
/// How long a note has been going by the time it is noticed.
const NOTICED: f32 = 0.002;
const FADE: f32 = 0.005;
/// A tail has ended after this long below hearing. Longer than any echo.
const QUIET: f32 = 1.5;
const LONGEST_TAIL: f32 = 60.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Empty,
    /// Waiting for the guitar.
    Armed,
    Recording,
    Playing,
    Layering,
    Stopped,
}

/// One recording, as long as the loop. It starts anywhere in the loop, and adds
/// to itself when it goes round more than once.
struct Layer {
    audio: Vec<Frame>,
    from: usize,
    filled: usize,
}

impl Layer {
    fn start(&mut self, from: usize) {
        (self.from, self.filled) = (from, 0);
    }
    fn place(&self, pos: usize, len: usize) -> usize {
        if pos >= self.from { pos - self.from } else { pos + len - self.from }
    }
    /// Memory that isn't filled yet holds old sound, so it is never read.
    fn at(&self, pos: usize, len: usize) -> Frame {
        let n = self.place(pos, len);
        if n < self.filled { self.audio[n] } else { [0.0; 2] }
    }
    fn add(&mut self, pos: usize, len: usize, x: Frame) {
        let n = self.place(pos, len);
        if n < self.filled {
            self.audio[n][0] += x[0];
            self.audio[n][1] += x[1];
        } else {
            self.audio[n] = x;
            self.filled = n + 1;
        }
    }
}

struct Loop {
    layers: Vec<Layer>,
    count: usize,
    len: usize,
    loaded: bool,
}

/// Plays out the effects after a recording ends.
struct Tail {
    fx: Effects,
    on: bool,
    layer: usize,
    pos: usize,
    feed: f32,
    level: f32,
    ending: bool,
    quiet: usize,
    left: usize,
}

struct Down {
    frames: usize,
    before: Mode,
}

enum Change {
    Clear,
    Swap,
    Load { audio: Vec<Frame>, len: usize },
}

struct Copying {
    to: Vec<Frame>,
    version: u32,
}

/// The sizes above in frames.
#[derive(Clone, Copy)]
struct Times {
    max: usize,
    hold: usize,
    shortest: usize,
    latest: usize,
    lead: usize,
    quiet: usize,
    tail: usize,
    noticed: usize,
    fade: f32,
    /// How quickly `level` falls, and `floor` falls and rises.
    eases: [f32; 3],
}

pub struct Looper {
    /// Off, recording starts with the tap itself.
    pub wait_for_guitar: bool,
    /// How loud the guitar is, and how loud it has been at its quietest lately.
    level: f32,
    floor: f32,
    t: Times,
    mode: Mode,
    /// The loop in use, and the one before it, for undoing a clear or a load.
    loops: [Loop; 2],
    now: usize,
    pos: usize,
    gain: f32,
    /// What was heard last, for taps that are reported late.
    past: Vec<Frame>,
    past_at: usize,
    lead: Vec<Frame>,
    /// How far the start of a take has faded in.
    rise: f32,
    tail: Tail,
    /// A layer on its way out after undo.
    leaving: Option<(usize, f32)>,
    down: Option<Down>,
    change: Option<Change>,
    spare: Option<Vec<Frame>>,
    copying: Option<Copying>,
    version: u32,
}

impl Looper {
    pub fn new(sr: f32, s: &Settings) -> Self {
        let n = |secs: f32| (secs * sr) as usize;
        let t = Times {
            max: n(MAX_SECONDS),
            hold: n(HOLD_SECONDS),
            shortest: n(SHORTEST),
            latest: n(LATEST),
            lead: n(LEAD),
            quiet: n(QUIET),
            tail: n(LONGEST_TAIL),
            noticed: n(NOTICED),
            fade: 1.0 / (FADE * sr),
            eases: [0.05, 0.05, 3.0].map(|secs| 1.0 - (-1.0 / (secs * sr)).exp()),
        };
        let empty = || Loop {
            layers: (0..MAX_LAYERS).map(|_| Layer { audio: vec![[0.0; 2]; t.max], from: 0, filled: 0 }).collect(),
            count: 0,
            len: 0,
            loaded: false,
        };
        Self {
            wait_for_guitar: true,
            level: 0.0,
            floor: 0.0,
            t,
            mode: Mode::Empty,
            loops: [empty(), empty()],
            now: 0,
            pos: 0,
            gain: 0.0,
            past: vec![[0.0; 2]; (t.latest + 3 * t.lead + 1).next_power_of_two()],
            past_at: 0,
            lead: vec![[0.0; 2]; t.lead],
            rise: 1.0,
            tail: Tail {
                fx: Effects::new(sr, s),
                on: false,
                layer: 0,
                pos: 0,
                feed: 0.0,
                level: 0.0,
                ending: false,
                quiet: 0,
                left: 0,
            },
            leaving: None,
            down: None,
            change: None,
            spare: None,
            copying: None,
            version: 0,
        }
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// Finished layers.
    pub fn layers(&self) -> usize {
        self.loops[self.now].count
    }

    /// Length of the loop in frames. While recording, how long it is so far.
    pub fn length(&self) -> usize {
        let l = &self.loops[self.now];
        match self.mode {
            Mode::Empty | Mode::Armed => 0,
            Mode::Recording => l.layers[0].filled,
            _ => l.len,
        }
    }

    pub fn position(&self) -> usize {
        match self.mode {
            Mode::Playing | Mode::Layering => self.pos,
            _ => 0,
        }
    }

    /// The most frames a loop can have, which is also the size `load` wants.
    pub fn room(&self) -> usize {
        self.t.max
    }

    pub fn can_undo(&self) -> bool {
        let l = &self.loops[self.now];
        let swap = (l.count == 0 || l.loaded) && self.loops[1 - self.now].count > 0;
        matches!(self.mode, Mode::Armed | Mode::Recording | Mode::Layering) || l.count > 1 || swap
    }

    /// The button went down `age` frames ago.
    pub(crate) fn press(&mut self, age: usize, fx: &Effects, s: &Settings) {
        if self.down.is_some() {
            return;
        }
        self.settle();
        let age = age.min(self.t.latest);
        self.down = Some(Down { frames: age, before: self.mode });
        match self.mode {
            Mode::Empty if self.wait_for_guitar => self.mode = Mode::Armed,
            Mode::Empty => self.record(age),
            Mode::Armed => self.mode = Mode::Empty,
            Mode::Recording => self.close(age, fx, s),
            Mode::Playing => self.layer(age),
            Mode::Layering => {
                self.loops[self.now].count += 1;
                self.version += 1;
                self.mode = Mode::Playing;
                self.ring_out(fx, s);
            }
            Mode::Stopped => {
                self.pos = 0;
                self.gain = 0.0;
                self.mode = Mode::Playing;
            }
        }
    }

    /// Stops at once. A recording or a layer ends here and is kept.
    pub(crate) fn stop_now(&mut self, age: usize, fx: &Effects, s: &Settings) {
        self.down = None;
        match self.mode {
            Mode::Armed => self.mode = Mode::Empty,
            Mode::Playing => self.stop(),
            Mode::Recording | Mode::Layering => {
                self.press(age, fx, s);
                self.hold();
                self.release();
            }
            Mode::Empty | Mode::Stopped => {}
        }
    }

    pub fn release(&mut self) {
        self.down = None;
    }

    /// Takes away the last layer, or the one being recorded. After a clear or a
    /// load it brings the old loop back.
    pub fn undo(&mut self) {
        self.settle();
        let count = self.layers();
        match self.mode {
            Mode::Recording | Mode::Armed => self.mode = Mode::Empty,
            Mode::Layering => self.drop_take(),
            _ if count > 1 => {
                self.loops[self.now].count -= 1;
                self.leaving = Some((count - 1, 1.0));
                if self.tail.layer == count - 1 {
                    self.tail.on = false;
                }
                self.version += 1;
            }
            _ if self.can_undo() => {
                self.change = Some(Change::Swap);
                self.stop();
            }
            _ => {}
        }
    }

    pub fn clear(&mut self) {
        self.settle();
        match self.mode {
            Mode::Recording | Mode::Armed => self.mode = Mode::Empty,
            Mode::Empty => {}
            _ => {
                if self.mode == Mode::Layering {
                    self.drop_take();
                }
                self.change = Some(Change::Clear);
                self.stop();
            }
        }
    }

    /// Takes a ready-made loop, in a buffer of `room()` frames of which the first
    /// `len` count. It waits, stopped. Gives the buffer back if it can't be used;
    /// otherwise an old one comes back from `take_spare`.
    pub fn load(&mut self, audio: Vec<Frame>, len: usize) -> Result<(), Vec<Frame>> {
        let busy = matches!(self.mode, Mode::Recording | Mode::Layering);
        if busy || self.spare.is_some() || audio.len() != self.t.max || len < self.t.shortest || len > self.t.max {
            return Err(audio);
        }
        self.settle();
        self.change = Some(Change::Load { audio, len });
        if self.mode != Mode::Empty {
            self.stop();
        }
        Ok(())
    }

    /// Memory that is no longer needed, to be freed away from the audio callback.
    pub fn take_spare(&mut self) -> Option<Vec<Frame>> {
        self.spare.take()
    }

    /// Asks for the loop as one recording. `to` must have space for `room()` frames.
    pub fn copy_to(&mut self, mut to: Vec<Frame>) {
        to.clear();
        self.copying = Some(Copying { to, version: self.version });
    }

    /// Copies a little at a time, so that a long loop can't cause a dropout, and
    /// hands the copy over when it is done. It is empty if there is no loop.
    pub fn copied(&mut self, frames: usize) -> Option<Vec<Frame>> {
        let c = self.copying.as_mut()?;
        let l = &self.loops[self.now];
        if c.version != self.version {
            c.to.clear();
            c.version = self.version;
        }
        // The end of the reverb belongs in the file too.
        if self.change.is_some() || (self.tail.on && l.count > 0) {
            return None;
        }
        let len = if l.count > 0 { l.len.min(c.to.capacity()) } else { 0 };
        for pos in c.to.len()..(c.to.len() + frames).min(len) {
            let mut x = [0.0; 2];
            for layer in &l.layers[..l.count] {
                let y = layer.at(pos, l.len);
                x = [x[0] + y[0], x[1] + y[1]];
            }
            c.to.push(x);
        }
        if c.to.len() < len {
            return None;
        }
        self.copying.take().map(|c| c.to)
    }

    /// The sound was interrupted. Finished layers stay; a take with a gap doesn't.
    pub(crate) fn interrupt(&mut self) {
        self.settle();
        match self.mode {
            Mode::Recording => self.mode = Mode::Empty,
            Mode::Layering => self.drop_take(),
            _ => {}
        }
        self.tail.on = false;
        self.down = None;
        self.past.fill([0.0; 2]);
    }

    /// Takes what the guitar sounds like now, and the bare guitar for the tail.
    /// Returns the loop.
    pub(crate) fn process(&mut self, guitar: f32, heard: Frame, fx: &Effects, s: &Settings) -> Frame {
        self.past_at = (self.past_at + 1) & (self.past.len() - 1);
        self.past[self.past_at] = heard;

        let started = self.listen(guitar * fx.input.now);

        // Read first, then write. What is recorded now, or still ringing, is being
        // heard live and must not come out of the loop as well until next time.
        let out = self.play();
        self.tail.process(guitar, &mut self.loops[self.now], &self.t);
        let heard = self.fade_in(heard);
        let l = &mut self.loops[self.now];
        match self.mode {
            Mode::Recording => {
                let first = &mut l.layers[0];
                first.add(first.filled, 0, heard);
                if first.filled == self.t.max {
                    self.close(0, fx, s);
                }
            }
            Mode::Layering => {
                // `play` has already moved on by one.
                let pos = if self.pos == 0 { l.len - 1 } else { self.pos - 1 };
                l.layers[l.count].add(pos, l.len, heard);
            }
            Mode::Armed if started => self.record(self.t.noticed),
            _ => {}
        }

        if let Some(d) = &mut self.down {
            d.frames += 1;
            if d.frames == self.t.hold {
                self.hold();
            }
        }
        out
    }

    /// Whether the guitar is playing, going by the bare signal.
    fn listen(&mut self, guitar: f32) -> bool {
        let [fall, down, up] = self.t.eases;
        let now = guitar.abs();
        let started = now > (self.floor * STANDS_OUT).clamp(STARTS.0, STARTS.1);
        self.level = now.max(self.level - self.level * fall);
        self.floor += (self.level - self.floor) * if self.level < self.floor { down } else { up };
        started
    }

    fn play(&mut self) -> Frame {
        let moving = matches!(self.mode, Mode::Playing | Mode::Layering);
        self.gain = (self.gain + if moving { self.t.fade } else { -self.t.fade }).clamp(0.0, 1.0);
        if self.gain == 0.0 {
            self.leaving = None;
            if self.change.is_some() {
                self.settle();
            }
            return [0.0; 2];
        }
        let l = &self.loops[self.now];
        let mut out = [0.0; 2];
        let layers = l.count + usize::from(self.mode == Mode::Layering);
        for layer in &l.layers[..layers] {
            let x = layer.at(self.pos, l.len);
            out = [out[0] + x[0], out[1] + x[1]];
        }
        if let Some((n, level)) = &mut self.leaving {
            let x = l.layers[*n].at(self.pos, l.len);
            out = [out[0] + x[0] * *level, out[1] + x[1] * *level];
            *level -= self.t.fade;
            if *level <= 0.0 {
                self.leaving = None;
            }
        }
        self.pos = if self.pos + 1 >= l.len { 0 } else { self.pos + 1 };
        out.map(|x| x * self.gain)
    }

    /// The button has been down too long for a tap: undo what it began, and stop.
    pub fn hold(&mut self) {
        let Some(down) = &mut self.down else { return };
        // It may be reported again later, but it only counts once.
        down.frames = down.frames.max(self.t.hold);
        let before = std::mem::replace(&mut down.before, Mode::Stopped);
        match (before, self.mode) {
            (Mode::Empty, Mode::Armed | Mode::Recording) => self.mode = Mode::Empty,
            (Mode::Playing, Mode::Layering) => self.drop_take(),
            _ => {}
        }
        if matches!(self.mode, Mode::Playing | Mode::Layering) {
            self.stop();
        }
    }

    fn stop(&mut self) {
        self.mode = Mode::Stopped;
    }

    fn drop_take(&mut self) {
        self.mode = Mode::Playing;
        self.leaving = Some((self.loops[self.now].count, 1.0));
    }

    fn heard(&self, back: usize) -> Frame {
        self.past[self.past_at.wrapping_sub(back) & (self.past.len() - 1)]
    }

    /// Gets ready for a take that began `age` frames ago. A note that is just
    /// starting is kept whole, with its lead. If something was ringing already,
    /// the take fades in instead, as the end of the loop fades out. Either way
    /// there is no click where the loop comes round.
    fn begin(&mut self, age: usize) {
        let lead = self.t.lead;
        let peak = |from: usize, to: usize| {
            (from..to).map(|n| self.heard(n)).fold(0.0f32, |m, x| m.max(x[0].abs()).max(x[1].abs()))
        };
        let before = peak(age + lead, age + 3 * lead);
        let fresh = before < FAINT || before < 0.25 * peak(age, age + lead);
        for n in 0..lead {
            let level = if fresh { (2.0 * n as f32 / lead as f32).min(1.0) } else { 0.0 };
            self.lead[n] = self.heard(age + lead - 1 - n).map(|x| x * level);
        }
        self.rise = if fresh { 1.0 } else { 0.0 };
    }

    fn fade_in(&mut self, x: Frame) -> Frame {
        self.rise = (self.rise + self.t.fade).min(1.0);
        x.map(|x| x * self.rise)
    }

    fn record(&mut self, age: usize) {
        self.mode = Mode::Recording;
        self.begin(age);
        self.forget_leaving(0);
        self.loops[self.now].layers[0].start(0);
        for n in 0..age {
            let x = self.fade_in(self.heard(age - 1 - n));
            self.loops[self.now].layers[0].add(n, 0, x);
        }
    }

    /// Ends the first recording, which sets the length of the loop.
    fn close(&mut self, age: usize, fx: &Effects, s: &Settings) {
        let lead = self.t.lead;
        let l = &mut self.loops[self.now];
        let first = &mut l.layers[0];
        let total = first.filled;
        let len = total.saturating_sub(age);
        if len < self.t.shortest {
            self.mode = Mode::Empty;
            return;
        }
        // What came in after the tap belongs to the next time round, and what came
        // just before the first tap belongs to the end.
        first.filled = len;
        for n in len..total {
            let x = first.audio[n];
            first.add((n - len) % len, len, x);
        }
        for n in 0..lead {
            first.add(len - lead + n, len, self.lead[n]);
        }
        (l.len, l.count, l.loaded) = (len, 1, false);
        self.loops[1 - self.now].count = 0;
        self.version += 1;
        self.pos = age % len;
        self.gain = 0.0;
        self.mode = Mode::Playing;
        self.ring_out(fx, s);
    }

    fn layer(&mut self, age: usize) {
        let (count, len) = (self.loops[self.now].count, self.loops[self.now].len);
        if count == MAX_LAYERS {
            return;
        }
        self.mode = Mode::Layering;
        self.forget_leaving(count);
        self.begin(age);
        let lead = self.t.lead;
        let from = (self.pos + 2 * len - (age + lead) % len) % len;
        self.loops[self.now].layers[count].start(from);
        for n in 0..lead + age {
            let x = if n < lead { self.lead[n] } else { self.fade_in(self.heard(lead + age - 1 - n)) };
            self.loops[self.now].layers[count].add((from + n) % len, len, x);
        }
    }

    fn forget_leaving(&mut self, layer: usize) {
        if self.leaving.is_some_and(|(n, _)| n == layer) {
            self.leaving = None;
        }
    }

    /// Lets the effects ring on into the layer that was just finished.
    fn ring_out(&mut self, fx: &Effects, s: &Settings) {
        let l = &mut self.loops[self.now];
        self.tail.cut(l, &self.t);
        let tail = &mut self.tail;
        tail.fx.clone_from(fx);
        tail.on = true;
        tail.layer = l.count - 1;
        tail.pos = self.pos;
        (tail.feed, tail.level) = (1.0, 1.0);
        // A held reverb never ends, and would pile up. It is long enough already.
        tail.ending = s.hold && s.reverb_on;
        (tail.quiet, tail.left) = (0, self.t.tail);
    }

    /// Carries out a change that was waiting for the loop to fade out.
    fn settle(&mut self) {
        let Some(change) = self.change.take() else { return };
        self.gain = 0.0;
        self.leaving = None;
        self.tail.on = false;
        self.version += 1;
        match change {
            Change::Clear => {
                self.now = 1 - self.now;
                let l = &mut self.loops[self.now];
                (l.count, l.loaded) = (0, false);
                self.mode = Mode::Empty;
            }
            Change::Swap => {
                self.now = 1 - self.now;
                self.mode = Mode::Stopped;
            }
            Change::Load { audio, len } => {
                if self.layers() > 0 {
                    self.now = 1 - self.now;
                }
                let l = &mut self.loops[self.now];
                self.spare = Some(std::mem::replace(&mut l.layers[0].audio, audio));
                (l.layers[0].from, l.layers[0].filled) = (0, len);
                (l.len, l.count, l.loaded) = (len, 1, true);
                self.mode = Mode::Stopped;
            }
        }
    }
}

impl Tail {
    fn process(&mut self, guitar: f32, l: &mut Loop, t: &Times) {
        if !self.on {
            return;
        }
        self.feed = (self.feed - t.fade).max(0.0);
        let (x, y) = self.fx.process(guitar * self.feed);
        if self.ending {
            self.level -= t.fade;
            if self.level <= 0.0 {
                self.on = false;
                return;
            }
        }
        l.layers[self.layer].add(self.pos, l.len, [x * self.level, y * self.level]);
        self.pos = if self.pos + 1 >= l.len { 0 } else { self.pos + 1 };
        self.quiet = if x.abs().max(y.abs()) < 1e-5 { self.quiet + 1 } else { 0 };
        self.left = self.left.saturating_sub(1);
        if self.quiet > t.quiet {
            self.on = false;
        }
        self.ending |= self.left == t.fade.recip() as usize + 1;
    }

    /// Ends it early, with a quick fade worked out on the spot.
    fn cut(&mut self, l: &mut Loop, t: &Times) {
        self.ending = true;
        while self.on {
            self.process(0.0, l, t);
        }
    }
}
