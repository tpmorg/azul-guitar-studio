//! Carries the looper's buttons to the audio callback and its state back to the
//! window, and reads and writes WAV files. The looper itself is in `dsp/`.
//!
//! The audio callback never waits and never frees memory: what it is done with
//! goes back to a helper thread.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use azul_dsp::{Engine, Frame, HOLD_SECONDS, MAX_SECONDS, Mode};

use crate::AzulParams;

enum Ask {
    Press(Instant),
    Release(Instant),
    Stop(Instant),
    Undo,
    Clear,
    Save(Vec<Frame>),
    Load(Vec<Frame>, usize),
}

/// The memory comes along so that it gets freed on the helper thread.
#[allow(dead_code)]
enum Answer {
    Saved(Vec<Frame>),
    Loaded(Vec<Frame>),
    Refused(Vec<Frame>),
}

/// What the window shows.
#[derive(Clone, Copy, Debug, Default)]
pub struct Status {
    pub mode: Mode,
    pub layers: usize,
    pub can_undo: bool,
    /// In seconds.
    pub length: f32,
    pub position: f32,
}

pub struct Link {
    ask: SyncSender<Ask>,
    asked: Mutex<Receiver<Ask>>,
    answer: SyncSender<Answer>,
    answered: Mutex<Receiver<Answer>>,
    mode: AtomicUsize,
    layers: AtomicUsize,
    can_undo: AtomicBool,
    length: AtomicUsize,
    position: AtomicUsize,
    room: AtomicUsize,
    rate: AtomicU32,
    /// A file is being saved or loaded.
    busy: AtomicBool,
    note: Mutex<Option<(String, Instant)>>,
}

const MODES: [Mode; 6] = [Mode::Empty, Mode::Armed, Mode::Recording, Mode::Playing, Mode::Layering, Mode::Stopped];

impl Default for Link {
    fn default() -> Self {
        let (ask, asked) = sync_channel(64);
        let (answer, answered) = sync_channel(4);
        let asked = Mutex::new(asked);
        // The first lock of a mutex can allocate, so do it here and not while playing.
        drop(asked.lock());
        Self {
            ask,
            asked,
            answer,
            answered: Mutex::new(answered),
            mode: AtomicUsize::new(0),
            layers: AtomicUsize::new(0),
            can_undo: AtomicBool::new(false),
            length: AtomicUsize::new(0),
            position: AtomicUsize::new(0),
            room: AtomicUsize::new(0),
            rate: AtomicU32::new(48_000),
            busy: AtomicBool::new(false),
            note: Mutex::new(None),
        }
    }
}

/// For the window and the keyboard.
impl Link {
    /// The button went down at `when`, which may be a moment ago.
    pub fn press(&self, when: Instant) {
        let _ = self.ask.try_send(Ask::Press(when));
    }
    pub fn release(&self, when: Instant) {
        let _ = self.ask.try_send(Ask::Release(when));
    }
    pub fn stop(&self, when: Instant) {
        let _ = self.ask.try_send(Ask::Stop(when));
    }
    pub fn undo(&self) {
        let _ = self.ask.try_send(Ask::Undo);
    }
    pub fn clear(&self) {
        let _ = self.ask.try_send(Ask::Clear);
    }

    pub fn status(&self) -> Status {
        let rate = self.rate.load(Relaxed) as f32;
        Status {
            mode: MODES[self.mode.load(Relaxed).min(MODES.len() - 1)],
            layers: self.layers.load(Relaxed),
            can_undo: self.can_undo.load(Relaxed),
            length: self.length.load(Relaxed) as f32 / rate,
            position: self.position.load(Relaxed) as f32 / rate,
        }
    }

    pub fn busy(&self) -> bool {
        self.busy.load(Relaxed)
    }

    /// A short message about the last file, for a few seconds.
    pub fn note(&self) -> Option<String> {
        let note = self.note.lock().ok()?;
        note.as_ref().filter(|(_, since)| since.elapsed() < Duration::from_secs(5)).map(|(words, _)| words.clone())
    }

    fn say(&self, words: impl Into<String>) {
        if let Ok(mut note) = self.note.lock() {
            *note = Some((words.into(), Instant::now()));
        }
    }

    fn wait(&self, longest: Duration) -> Option<Answer> {
        self.answered.lock().ok()?.recv_timeout(longest).ok()
    }

    /// Gets the loop from the audio callback and writes it to a file.
    fn save(&self, path: &Path) -> Result<(), &'static str> {
        self.forget_old_answers();
        let room = Vec::with_capacity(self.room.load(Relaxed));
        self.ask.try_send(Ask::Save(room)).map_err(|_| "TRY AGAIN")?;
        // It waits for the reverb to ring out, which takes a minute at most.
        match self.wait(Duration::from_secs(90)) {
            Some(Answer::Saved(audio)) if audio.is_empty() => Err("NOTHING TO SAVE"),
            Some(Answer::Saved(audio)) => {
                write_wav(path, &audio, self.rate.load(Relaxed)).map_err(|_| "COULDN'T WRITE THE FILE")
            }
            _ => Err("COULDN'T SAVE"),
        }
    }

    fn load(&self, path: &Path) -> Result<(), &'static str> {
        self.forget_old_answers();
        let (room, rate) = (self.room.load(Relaxed), self.rate.load(Relaxed));
        let mut audio = read_wav(path, rate)?;
        let len = audio.len();
        if len > room {
            return Err("LONGER THAN 5 MINUTES");
        }
        // Less than this can't be told from a slip.
        if len < rate as usize / 4 {
            return Err("TOO SHORT TO LOOP");
        }
        audio.resize(room, [0.0; 2]);
        self.ask.try_send(Ask::Load(audio, len)).map_err(|_| "TRY AGAIN")?;
        match self.wait(Duration::from_secs(5)) {
            Some(Answer::Loaded(_)) => Ok(()),
            Some(Answer::Refused(_)) => Err("FINISH RECORDING FIRST"),
            _ => Err("COULDN'T LOAD"),
        }
    }

    fn forget_old_answers(&self) {
        while self.wait(Duration::ZERO).is_some() {}
    }
}

/// Asks where, then works on another thread so that the window and the loop go on.
pub fn choose_file(params: &Arc<AzulParams>, save: bool) {
    let link = &params.looper;
    if link.busy.swap(true, Relaxed) {
        return;
    }
    let dialog = rfd::AsyncFileDialog::new().add_filter("WAV audio", &["wav"]);
    // Opening it has to happen here, on the window's own thread.
    let chosen: std::pin::Pin<Box<dyn Future<Output = Option<rfd::FileHandle>> + Send>> = if save {
        Box::pin(dialog.set_file_name("Loop.wav").save_file())
    } else {
        Box::pin(dialog.pick_file())
    };
    let params = params.clone();
    std::thread::spawn(move || {
        let link = &params.looper;
        if let Some(file) = pollster::block_on(chosen) {
            let path: PathBuf = file.path().into();
            let name = path.file_stem().unwrap_or_default().to_string_lossy().to_uppercase();
            link.say(if save { "SAVING" } else { "LOADING" });
            let done = if save { link.save(&path) } else { link.load(&path) };
            match done {
                Ok(()) if save => link.say(format!("SAVED {name}")),
                Ok(()) => link.say(format!("LOADED {name}")),
                Err(why) => link.say(why),
            }
        }
        link.busy.store(false, Relaxed);
    });
}

/// For the audio callback.
impl Link {
    pub fn prepare(&self, engine: &Engine, rate: f64) {
        self.rate.store(rate as u32, Relaxed);
        self.room.store(engine.looper.room(), Relaxed);
        self.publish(engine);
    }

    /// Passes on what was asked since the last block.
    pub fn serve(&self, engine: &mut Engine, down: &mut Option<Instant>) {
        let rate = f64::from(self.rate.load(Relaxed));
        let Ok(asked) = self.asked.try_lock() else { return };
        let age = |when: Instant| (when.elapsed().as_secs_f64() * rate) as usize;
        while let Ok(ask) = asked.try_recv() {
            match ask {
                Ask::Press(when) => {
                    *down = Some(when);
                    engine.press(age(when));
                }
                Ask::Release(when) => {
                    // If the news is late, the looper has not counted the whole hold.
                    let long = down.take().is_some_and(|d| when.saturating_duration_since(d).as_secs_f32() >= HOLD_SECONDS);
                    if long {
                        engine.looper.hold();
                    }
                    engine.looper.release();
                }
                Ask::Stop(when) => {
                    *down = None;
                    engine.stop(age(when));
                }
                Ask::Undo => engine.looper.undo(),
                Ask::Clear => engine.looper.clear(),
                Ask::Save(to) => engine.looper.copy_to(to),
                Ask::Load(audio, len) => {
                    if let Err(audio) = engine.looper.load(audio, len) {
                        self.reply(Answer::Refused(audio));
                    }
                }
            }
        }
    }

    pub fn publish(&self, engine: &Engine) {
        let l = &engine.looper;
        self.mode.store(MODES.iter().position(|m| *m == l.mode()).unwrap_or(0), Relaxed);
        self.layers.store(l.layers(), Relaxed);
        self.can_undo.store(l.can_undo(), Relaxed);
        self.length.store(l.length(), Relaxed);
        self.position.store(l.position(), Relaxed);
    }

    /// Hands back finished copies and old memory.
    pub fn return_memory(&self, engine: &mut Engine) {
        if let Some(copy) = engine.looper.copied(4096) {
            self.reply(Answer::Saved(copy));
        }
        if let Some(old) = engine.looper.take_spare() {
            self.reply(Answer::Loaded(old));
        }
    }

    fn reply(&self, answer: Answer) {
        // Nobody is listening if this fails. Freeing it here could cause a dropout.
        if let Err(lost) = self.answer.try_send(answer) {
            std::mem::forget(lost);
        }
    }
}

fn write_wav(path: &Path, audio: &[Frame], rate: u32) -> Result<(), hound::Error> {
    // 32-bit float, because layers on top of each other can pass full scale.
    let spec = hound::WavSpec { channels: 2, sample_rate: rate, bits_per_sample: 32, sample_format: hound::SampleFormat::Float };
    let mut w = hound::WavWriter::create(path, spec)?;
    for x in audio.iter().flatten() {
        w.write_sample(*x)?;
    }
    w.finalize()
}

fn read_wav(path: &Path, rate: u32) -> Result<Vec<Frame>, &'static str> {
    const BAD: &str = "CAN'T READ THIS FILE";
    let mut r = hound::WavReader::open(path).map_err(|_| BAD)?;
    let spec = r.spec();
    if r.duration() as f32 > MAX_SECONDS * spec.sample_rate as f32 {
        return Err("LONGER THAN 5 MINUTES");
    }
    let samples: Result<Vec<f32>, _> = match spec.sample_format {
        hound::SampleFormat::Float => r.samples::<f32>().collect(),
        hound::SampleFormat::Int => {
            let top = (1i64 << (spec.bits_per_sample - 1)) as f32;
            r.samples::<i32>().map(|s| s.map(|s| s as f32 / top)).collect()
        }
    };
    let samples = samples.map_err(|_| BAD)?;
    let clean = |x: f32| if x.is_finite() { x.clamp(-8.0, 8.0) } else { 0.0 };
    let audio = samples
        .chunks_exact(spec.channels as usize)
        .map(|c| [clean(c[0]), clean(*c.get(1).unwrap_or(&c[0]))])
        .collect();
    Ok(if spec.sample_rate == rate { audio } else { resample(&audio, spec.sample_rate, rate) })
}

/// Changes the sample rate. The end leads back into the start, as in a loop.
fn resample(x: &[Frame], from: u32, to: u32) -> Vec<Frame> {
    use std::f64::consts::PI;
    if x.is_empty() {
        return Vec::new();
    }
    const REACH: i64 = 24;
    let len = (x.len() as f64 * f64::from(to) / f64::from(from)).round().max(1.0) as usize;
    let step = x.len() as f64 / len as f64;
    // Going down, what is too high for the new rate has to go.
    let cut = (1.0 / step).min(1.0);
    let reach = (REACH as f64 / cut).ceil();
    (0..len)
        .map(|n| {
            let at = n as f64 * step;
            let mid = at.floor() as i64;
            let (mut sum, mut all) = ([0.0f64; 2], 0.0);
            for k in mid - reach as i64 + 1..=mid + reach as i64 {
                let d = at - k as f64;
                let sinc = if d.abs() < 1e-9 { 1.0 } else { (PI * d * cut).sin() / (PI * d * cut) };
                let w = sinc * (0.5 + 0.5 * (PI * (d / reach).clamp(-1.0, 1.0)).cos());
                let s = x[k.rem_euclid(x.len() as i64) as usize];
                sum = [sum[0] + w * f64::from(s[0]), sum[1] + w * f64::from(s[1])];
                all += w;
            }
            sum.map(|v| (v / all) as f32)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use azul_dsp::Settings;

    fn block(link: &Link, e: &mut Engine, down: &mut Option<Instant>, input: f32) {
        link.serve(e, down);
        for _ in 0..128 {
            e.process(input);
        }
        link.return_memory(e);
        link.publish(e);
    }

    /// Stands in for the audio device while a file is saved or loaded.
    fn while_playing<T: Send>(link: &Link, e: &mut Engine, job: impl FnOnce() -> T + Send) -> T {
        std::thread::scope(|s| {
            let job = s.spawn(job);
            while !job.is_finished() {
                block(link, e, &mut None, 0.0);
            }
            job.join().unwrap()
        })
    }

    #[test]
    fn a_loop_goes_to_a_file_and_back() {
        let s = Settings { delay_on: false, reverb_on: false, reverb_mix: 0.0, ..Settings::default() };
        let mut e = Engine::new(48_000.0, &s);
        let (link, mut down) = (Link::default(), None);
        link.prepare(&e, 48_000.0);
        let path = std::env::temp_dir().join(format!("azul-loop-test-{}.wav", std::process::id()));
        assert_eq!(while_playing(&link, &mut e, || link.save(&path)), Err("NOTHING TO SAVE"));

        for _ in 0..2 {
            link.press(Instant::now());
            link.release(Instant::now());
            for n in 0..400 {
                block(&link, &mut e, &mut down, (n as f32 * 0.7).sin() * 0.2);
            }
        }
        assert_eq!(link.status().mode, Mode::Playing);
        let length = e.looper.length();
        assert_eq!(while_playing(&link, &mut e, || link.save(&path)), Ok(()));
        let saved = read_wav(&path, 48_000).unwrap();
        assert_eq!(saved.len(), length);
        assert!(saved.iter().any(|x| x[0].abs() > 0.01));

        assert_eq!(while_playing(&link, &mut e, || link.load(&path)), Ok(()));
        assert_eq!((e.looper.mode(), e.looper.length()), (Mode::Stopped, length));
        std::fs::remove_file(&path).unwrap();
        assert!(link.load(&path).is_err());
    }

    #[test]
    fn a_hold_counts_even_if_the_news_is_late() {
        let mut e = Engine::new(48_000.0, &Settings::default());
        let (link, mut down) = (Link::default(), None);
        link.prepare(&e, 48_000.0);
        // Both arrive at once, after the window was stuck for a second.
        let now = Instant::now();
        link.press(now - Duration::from_millis(900));
        link.release(now - Duration::from_millis(100));
        block(&link, &mut e, &mut down, 0.1);
        assert_eq!(link.status().mode, Mode::Empty);
    }

    #[test]
    fn a_file_at_another_rate_keeps_its_pitch_and_length() {
        let tone = |rate: f32, n: usize| (n as f32 * 440.0 / rate * std::f32::consts::TAU).sin() * 0.5;
        for (from, to) in [(44_100, 48_000), (96_000, 48_000)] {
            let x: Vec<Frame> = (0..from as usize).map(|n| [tone(from as f32, n); 2]).collect();
            let y = resample(&x, from, to);
            assert_eq!(y.len(), to as usize);
            for (n, v) in y.iter().enumerate() {
                assert!((v[0] - tone(to as f32, n)).abs() < 2e-3, "{from} to {to}, {n}: {}", v[0]);
            }
        }
    }
}
