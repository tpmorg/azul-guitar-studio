//! Tests of the looper. Times are in samples, because that is how exact it is.

use azul_dsp::{Engine, MAX_LAYERS, Mode, Settings, Space};

const SR: f32 = 48_000.0;
const TAP: usize = 4_000;
const HOLD: usize = 40_000;

/// Everything off, so that what goes in is what comes out.
fn dry() -> Settings {
    Settings { amp_on: false, delay_on: false, delay_mix: 0.0, reverb_on: false, reverb_mix: 0.0, ..Settings::default() }
}

/// An engine with a clock, and a guitar given as a function of the time.
struct Rig<F: Fn(usize) -> f32> {
    e: Engine,
    n: usize,
    guitar: F,
    out: Vec<f32>,
}

impl<F: Fn(usize) -> f32> Rig<F> {
    /// Starts recording with the tap, so that every time is known exactly.
    fn new(s: Settings, guitar: F) -> Self {
        let mut r = Self::waiting(s, guitar);
        r.e.looper.wait_for_guitar = false;
        r
    }
    /// Waits for the guitar, as the app does.
    fn waiting(s: Settings, guitar: F) -> Self {
        Self { e: Engine::new(SR, &s), n: 0, guitar, out: Vec::new() }
    }
    fn to(&mut self, until: usize) -> &mut Self {
        while self.n < until {
            let x = self.e.process((self.guitar)(self.n));
            self.out.push(x.0);
            self.n += 1;
        }
        self
    }
    /// Taps at a time, but only tells the looper `late` samples afterwards.
    fn tap(&mut self, at: usize, late: usize) -> &mut Self {
        self.to(at + late);
        self.e.press(late);
        self.to(at + TAP);
        self.e.looper.release();
        self
    }
    fn hold(&mut self, at: usize) -> &mut Self {
        self.to(at);
        self.e.press(0);
        self.to(at + HOLD);
        self.e.looper.release();
        self
    }
    fn mode(&self) -> Mode {
        self.e.looper.mode()
    }
    fn saved(&mut self) -> Vec<[f32; 2]> {
        let room = self.e.looper.room();
        self.e.looper.copy_to(Vec::with_capacity(room));
        loop {
            if let Some(c) = self.e.looper.copied(8192) {
                return c;
            }
            let next = self.n + 128;
            self.to(next);
        }
    }
}

/// Repeatable noise, different at every sample, so that any slip shows.
fn noise(n: usize) -> f32 {
    let x = (n as u32).wrapping_mul(0x9E37_79B9);
    let x = (x ^ (x >> 15)).wrapping_mul(0x85EB_CA6B);
    ((x ^ (x >> 13)) & 0xffff) as f32 / 65535.0 * 0.4 - 0.2
}

fn during(from: usize, to: usize) -> impl Fn(usize) -> f32 {
    move |n| if (from..to).contains(&n) { noise(n) } else { 0.0 }
}

fn same(a: &[f32], b: impl Fn(usize) -> f32) {
    for (n, x) in a.iter().enumerate() {
        assert!((x - b(n)).abs() < 1e-5, "sample {n}: {x} instead of {}", b(n));
    }
}

fn biggest_step(x: &[f32]) -> f32 {
    x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max)
}

#[test]
fn comes_round_on_the_exact_sample() {
    // Each tap is reported late by a different amount.
    for (a, b) in [(0, 0), (700, 0), (0, 700), (333, 1201), (11_000, 5)] {
        let mut r = Rig::new(dry(), during(20_000, 68_000));
        r.tap(20_000, a).tap(68_000, b);
        assert_eq!(r.mode(), Mode::Playing);
        assert_eq!(r.e.looper.length(), 48_000);
        r.to(68_000 + 48_000 * 10);
        // The ninth time round is still in step to the sample.
        same(&r.out[68_000 + 48_000 * 9 - 47_000..][..46_000], |n| noise(21_000 + n));
    }
}

#[test]
fn the_first_pass_starts_at_once() {
    let mut r = Rig::new(dry(), during(20_000, 68_000));
    r.tap(20_000, 200).tap(68_000, 200).to(100_000);
    same(&r.out[68_000 + 500..][..20_000], |n| noise(20_500 + n));
}

#[test]
fn a_long_note_has_no_click_where_the_loop_comes_round() {
    // 200 whole turns fit in the loop, so a perfect join can't be seen at all.
    let sine = |n: usize| (n as f32 / 240.0 * std::f32::consts::TAU).sin() * 0.3;
    let mut r = Rig::new(dry(), move |n| if n < 70_000 { sine(n) } else { 0.0 });
    r.tap(20_160, 0).tap(68_160, 0).to(300_000);
    let pass = &r.out[120_000..290_000];
    assert!(biggest_step(pass) < 0.0082, "{}", biggest_step(pass));
    assert!(pass.iter().fold(0.0f32, |m, x| m.max(*x)) < 0.303);
}

#[test]
fn a_note_just_before_the_tap_keeps_its_start() {
    // Picked 8 ms before the tap.
    let mut r = Rig::new(dry(), during(20_000 - 384, 40_000));
    r.tap(20_000, 100).tap(68_000, 100).to(200_000);
    same(&r.out[116_000 - 384..][..10_000], |n| noise(20_000 - 384 + n));
}

#[test]
fn layers_add_up_and_undo_takes_them_off_again() {
    let mut r = Rig::new(dry(), |n| match n {
        20_000..68_000 => noise(n),
        120_000..130_000 => noise(n) * 0.5,
        _ => 0.0,
    });
    // The second layer starts in the middle and is ended on the next pass.
    r.tap(20_000, 0).tap(68_000, 0).tap(118_000, 300);
    assert_eq!(r.mode(), Mode::Layering);
    r.tap(150_000, 300);
    assert_eq!((r.mode(), r.e.looper.layers()), (Mode::Playing, 2));
    r.to(164_000 + 48_000);
    let both = |n: usize| noise(20_000 + n) + if (4_000..14_000).contains(&n) { noise(116_000 + n) * 0.5 } else { 0.0 };
    same(&r.out[164_000 + 1_000..][..46_000], |n| both(n + 1_000));
    r.e.looper.undo();
    r.to(400_000);
    assert_eq!(r.e.looper.layers(), 1);
    same(&r.out[68_000 + 48_000 * 5 + 1_000..][..46_000], |n| noise(21_000 + n));
}

#[test]
fn a_layer_can_go_round_more_than_once() {
    let mut r = Rig::new(dry(), |n| if n >= 68_000 && n < 68_000 + 48_000 * 3 { 0.05 } else { 0.0 });
    r.tap(20_000, 0).tap(68_000, 0).tap(75_000, 0).to(68_000 + 48_000 * 3);
    r.tap(68_000 + 48_000 * 3, 0).to(68_000 + 48_000 * 5);
    // Three passes on top of each other, except before the layer began.
    let last = &r.out[68_000 + 48_000 * 4..];
    assert!((last[3_000] - 0.1).abs() < 1e-4, "{}", last[3_000]);
    assert!((last[30_000] - 0.15).abs() < 1e-4, "{}", last[30_000]);
}

#[test]
fn a_hold_stops_and_leaves_nothing_behind() {
    // While empty: no recording.
    let mut r = Rig::new(dry(), noise);
    r.hold(20_000);
    assert_eq!((r.mode(), r.e.looper.length()), (Mode::Empty, 0));

    // While looping: no layer, and then silence.
    let mut r = Rig::new(dry(), during(20_000, 68_000));
    r.tap(20_000, 0).tap(68_000, 0).hold(150_000);
    assert_eq!((r.mode(), r.e.looper.layers()), (Mode::Stopped, 1));
    assert!(r.out[150_000 + 29_100..].iter().all(|x| *x == 0.0));
    assert!(biggest_step(&r.out[150_000 + 28_000..]) < 0.41);
    // A tap starts it again from the top.
    r.tap(200_000, 90).to(250_000);
    same(&r.out[200_000 + 90 + 300..][..40_000], |n| noise(20_300 + n));

    // While layering: the layer ends where the hold began, and is kept.
    let mut r = Rig::new(dry(), during(20_000, 300_000));
    r.tap(20_000, 0).tap(68_000, 0).tap(80_000, 0).hold(90_000);
    assert_eq!((r.mode(), r.e.looper.layers()), (Mode::Stopped, 2));
    let saved = r.saved();
    assert!((saved[15_000][0] - noise(35_000) - noise(83_000)).abs() < 1e-5);
    assert!((saved[25_000][0] - noise(45_000)).abs() < 1e-5, "the hold went into the layer");

    // While recording: the loop ends where the hold began.
    let mut r = Rig::new(dry(), noise);
    r.tap(20_000, 0).hold(68_000);
    assert_eq!((r.mode(), r.e.looper.length()), (Mode::Stopped, 48_000));
}

#[test]
fn a_slip_is_not_a_loop() {
    let mut r = Rig::new(dry(), noise);
    r.tap(20_000, 0).tap(26_000, 0).to(40_000);
    assert_eq!(r.mode(), Mode::Empty);
}

#[test]
fn the_reverb_rings_on_into_the_start_of_the_loop() {
    // A burst right before the end: its reverb belongs at the start.
    let wet = Settings { amp_on: false, delay_on: false, space: Space::Cloud, decay_s: 6.0, reverb_mix: 0.6, ..Settings::default() };
    let burst = during(100_000, 110_000);
    let mut plain = Rig::new(wet, &burst);
    plain.to(116_000 + 96_000);

    let mut r = Rig::new(wet, &burst);
    r.tap(20_000, 0).tap(116_000, 0);
    // A new tone right after the tap doesn't touch what was played before it.
    r.e.set(&dry());
    r.to(116_000 + 96_000 * 2);
    let second = &r.out[116_000 + 96_000..][..70_000];
    let wanted = &plain.out[116_000..][..70_000];
    let level = |x: &[f32]| (x.iter().map(|x| x * x).sum::<f32>() / x.len() as f32).sqrt();
    let off: Vec<f32> = second.iter().zip(wanted).map(|(a, b)| a - b).collect();
    assert!(level(wanted) > 0.005, "the test hears nothing: {}", level(wanted));
    assert!(level(&off) < level(wanted) * 0.02, "{} against {}", level(&off), level(wanted));
}

#[test]
fn the_tail_is_not_heard_twice_on_the_first_pass() {
    let wet = Settings { amp_on: false, delay_on: false, decay_s: 6.0, reverb_mix: 0.6, ..Settings::default() };
    let burst = during(100_000, 110_000);
    let mut plain = Rig::new(wet, &burst);
    plain.to(200_000);
    let mut r = Rig::new(wet, &burst);
    r.tap(20_000, 0).tap(116_000, 0).to(190_000);
    same(&r.out[116_000..180_000], |n| plain.out[116_000 + n]);
}

#[test]
fn a_held_reverb_does_not_pile_up() {
    let s = Settings { amp_on: false, delay_on: false, decay_s: 6.0, reverb_mix: 0.6, ..Settings::default() };
    let mut r = Rig::new(s, during(0, 20_000));
    r.to(20_000);
    r.e.set(&Settings { hold: true, ..s });
    r.tap(60_000, 0).tap(108_000, 0);
    r.e.set(&dry());
    r.to(108_000 + 48_000 * 2);
    let peak = |x: &[f32]| x.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    let first = peak(&r.out[108_000 + 48_000..]);
    r.to(108_000 + 48_000 * 20);
    let last = peak(&r.out[108_000 + 48_000 * 19..]);
    assert!(last <= first * 1.01 && last > 0.001, "{first} then {last}");
}

#[test]
fn clear_can_be_undone_until_something_new_is_recorded() {
    let mut r = Rig::new(dry(), during(20_000, 68_000));
    r.tap(20_000, 0).tap(68_000, 0).to(130_000);
    r.e.looper.clear();
    r.to(140_000);
    assert_eq!(r.mode(), Mode::Empty);
    assert!(r.e.looper.can_undo());
    r.e.looper.undo();
    r.to(150_000);
    assert_eq!((r.mode(), r.e.looper.length()), (Mode::Stopped, 48_000));
    r.e.looper.clear();
    r.tap(160_000, 0).tap(190_000, 0);
    assert!(!r.e.looper.can_undo());
    assert_eq!(r.e.looper.length(), 30_000);
}

#[test]
fn a_saved_loop_loads_back_the_same() {
    let mut r = Rig::new(dry(), during(20_000, 68_000));
    r.tap(20_000, 0).tap(68_000, 0).tap(90_000, 0).tap(100_000, 0);
    let saved = r.saved();
    assert_eq!(saved.len(), 48_000);

    let mut other = Rig::new(dry(), |_| 0.0);
    let mut room = vec![[0.0; 2]; other.e.looper.room()];
    room[..saved.len()].copy_from_slice(&saved);
    assert!(other.e.looper.load(room, saved.len()).is_ok());
    other.to(10);
    assert_eq!(other.mode(), Mode::Stopped);
    assert!(other.e.looper.take_spare().is_some());
    other.tap(1_000, 0).to(60_000);
    same(&other.out[2_000..40_000], |n| saved[1_000 + n][0]);
    assert_eq!(other.saved(), saved);
}

#[test]
fn loading_over_a_loop_can_be_undone_but_never_ends_a_take() {
    let mut r = Rig::new(dry(), during(20_000, 68_000));
    let room = r.e.looper.room();
    r.tap(20_000, 0);
    assert!(r.e.looper.load(vec![[0.1; 2]; room], 20_000).is_err());
    r.tap(68_000, 0);
    assert!(r.e.looper.load(vec![[0.1; 2]; room], 20_000).is_ok());
    r.to(80_000);
    assert_eq!((r.mode(), r.e.looper.length()), (Mode::Stopped, 20_000));
    r.e.looper.undo();
    r.to(90_000);
    assert_eq!((r.mode(), r.e.looper.length()), (Mode::Stopped, 48_000));
}

#[test]
fn stops_adding_layers_when_it_is_full() {
    let mut r = Rig::new(dry(), |_| 0.01);
    r.tap(20_000, 0);
    for n in 0..MAX_LAYERS * 2 + 4 {
        r.tap(40_000 + n * 20_000, 50);
    }
    assert_eq!((r.mode(), r.e.looper.layers()), (Mode::Playing, MAX_LAYERS));
}

#[test]
fn a_reset_keeps_the_loop_and_drops_a_broken_take() {
    let mut r = Rig::new(dry(), during(20_000, 68_000));
    r.tap(20_000, 0).tap(68_000, 0).tap(80_000, 0);
    r.e.reset(SR, &dry());
    assert_eq!((r.mode(), r.e.looper.layers(), r.e.looper.length()), (Mode::Playing, 1, 48_000));
    r.e.reset(44_100.0, &dry());
    assert_eq!(r.mode(), Mode::Empty);
}

#[test]
fn loop_level_and_volume_work_while_it_plays() {
    let mut r = Rig::new(dry(), |n| if (20_000..68_000).contains(&n) { 0.2 } else { 0.0 });
    r.tap(20_000, 0).tap(68_000, 0).to(80_000);
    r.e.set(&Settings { loop_db: -6.0, output_db: -6.0, ..dry() });
    r.to(100_000);
    let wanted = 0.2 * 10f32.powf(-12.0 / 20.0);
    assert!((r.out[99_000] - wanted).abs() < 1e-3, "{} {wanted}", r.out[99_000]);
}

/// A plucked note: a sharp start, then a slow fade.
fn pluck(n: usize, at: usize, level: f32) -> f32 {
    if n < at {
        return 0.0;
    }
    let t = (n - at) as f32 / SR;
    (t * 220.0 * std::f32::consts::TAU).cos() * (-t * 2.0).exp() * level
}

/// Mains hum, as loud as a poor cable might make it.
fn hum(n: usize) -> f32 {
    (n as f32 / SR * 60.0 * std::f32::consts::TAU).sin() * 0.006
}

#[test]
fn recording_waits_for_the_first_note() {
    for level in [0.03, 0.1, 0.6] {
        let mut r = Rig::waiting(dry(), move |n| hum(n) + pluck(n, 200_000, level));
        // Three seconds of nothing but hum.
        r.tap(50_000, 100).to(199_990);
        assert_eq!((r.mode(), r.e.looper.length()), (Mode::Armed, 0));
        r.tap(296_000, 100);
        // The loop runs from the note to the tap, give or take 2 ms.
        let off = r.e.looper.length() as i64 - 96_000;
        assert_eq!(r.mode(), Mode::Playing);
        assert!((0..=96).contains(&off), "{level}: {off}");
        // The note comes round whole, with its sharp start.
        let length = r.e.looper.length();
        r.to(296_000 + length + 10_000);
        let round = &r.out[296_000 + length - 200..][..1_000];
        assert!(round.iter().fold(0.0f32, |m, x| m.max(*x)) > level * 0.95, "{level}");
    }
}

#[test]
fn a_new_note_starts_it_even_over_ringing_strings() {
    let mut r = Rig::waiting(dry(), |n| pluck(n, 0, 0.1) + pluck(n, 100_000, 0.3));
    r.tap(80_000, 0).to(99_990);
    assert_eq!(r.mode(), Mode::Armed);
    r.to(100_100);
    assert_eq!(r.mode(), Mode::Recording);
}

#[test]
fn steady_playing_starts_it_right_away() {
    let mut r = Rig::waiting(dry(), |n| noise(n));
    r.to(300_000);
    r.e.press(0);
    r.to(300_100);
    assert_eq!(r.mode(), Mode::Recording);
}

#[test]
fn waiting_can_be_called_off() {
    let mut r = Rig::waiting(dry(), |_| 0.0);
    r.tap(20_000, 0);
    assert_eq!(r.mode(), Mode::Armed);
    r.tap(40_000, 0);
    assert_eq!(r.mode(), Mode::Empty);
    r.hold(60_000);
    assert_eq!(r.mode(), Mode::Empty);
    r.tap(120_000, 0);
    r.e.stop(0);
    assert_eq!(r.mode(), Mode::Empty);
}

#[test]
fn stop_works_from_anywhere_and_keeps_what_was_played() {
    // Looping.
    let mut r = Rig::new(dry(), during(20_000, 300_000));
    r.tap(20_000, 0).tap(68_000, 0).to(80_000);
    r.e.stop(0);
    assert_eq!((r.mode(), r.e.looper.layers()), (Mode::Stopped, 1));
    // Layering, with the button still down.
    r.tap(90_000, 0).tap(100_000, 0).to(120_000);
    r.e.press(0);
    r.e.looper.release();
    r.to(125_000);
    r.tap(130_000, 0).to(140_000);
    let before = r.e.looper.layers();
    r.e.stop(0);
    assert_eq!((r.mode(), r.e.looper.layers()), (Mode::Stopped, before + 1));
    r.to(400_000);
    assert!(r.out[310_000..].iter().all(|x| *x == 0.0));
    // Recording: the loop ends here, exactly.
    let mut r = Rig::new(dry(), during(20_000, 300_000));
    r.tap(20_000, 0).to(68_200);
    r.e.stop(200);
    assert_eq!((r.mode(), r.e.looper.length()), (Mode::Stopped, 48_000));
}
