use vguitar_dsp::{Engine, Settings};

const SR: f32 = 48_000.0;

fn dry() -> Settings {
    Settings { amp_on: false, chorus_on: false, delay_on: false, delay_mix: 0.0, reverb_on: false, reverb_mix: 0.0, ..Settings::default() }
}

fn run(sr: f32, s: Settings, secs: f32, input: impl Fn(usize) -> f32) -> Vec<(f32, f32)> {
    let mut e = Engine::new(sr, &s);
    (0..(secs * sr) as usize).map(|n| e.process(input(n))).collect()
}

fn click(n: usize) -> f32 {
    if n == 0 { 0.5 } else { 0.0 }
}

fn sine(freq: f32, level: f32) -> impl Fn(usize) -> f32 {
    move |n| (n as f64 * f64::from(freq) * std::f64::consts::TAU / f64::from(SR)).sin() as f32 * level
}

fn rms(x: &[(f32, f32)]) -> f32 {
    (x.iter().map(|(l, r)| (l * l + r * r) / 2.0).sum::<f32>() / x.len() as f32).sqrt()
}

fn to_db(x: f32) -> f32 {
    20.0 * x.max(1e-12).log10()
}

/// How much of `freq` is in the left channel.
fn level_at(x: &[(f32, f32)], freq: f32) -> f32 {
    let (mut re, mut im) = (0.0f64, 0.0f64);
    for (n, (l, _)) in x.iter().enumerate() {
        let a = n as f64 * f64::from(freq) * std::f64::consts::TAU / f64::from(SR);
        re += f64::from(*l) * a.cos();
        im += f64::from(*l) * a.sin();
    }
    (2.0 * re.hypot(im) / x.len() as f64) as f32
}

#[test]
fn everything_off_leaves_the_guitar_alone() {
    let input = sine(220.0, 0.5);
    for (n, (l, r)) in run(SR, dry(), 0.5, &input).into_iter().enumerate() {
        assert!((l - input(n)).abs() < 1e-5 && (r - input(n)).abs() < 1e-5, "sample {n}");
    }
}

#[test]
fn echoes_arrive_on_time_and_fade() {
    let s = Settings { delay_on: true, delay_ms: 250.0, repeats: 0.5, delay_mix: 1.0, ..dry() };
    let out = run(SR, s, 1.0, click);
    assert_eq!(out.iter().skip(10).position(|x| x.0.abs() > 0.1).unwrap() + 10, 12_000);
    let echo = |i: usize| out[i * 12_000 - 200..i * 12_000 + 400].iter().map(|x| x.0).sum::<f32>();
    assert!((echo(2) / echo(1) - 0.5).abs() < 0.03, "{}", echo(2) / echo(1));
}

#[test]
fn reverb_decay_matches_the_knob() {
    for decay in [1.5, 4.0, 10.0] {
        for size in [0.2, 0.7, 1.0] {
            let s = Settings { reverb_on: true, reverb_mix: 1.0, decay_s: decay, size, tone_hz: 12_000.0, ..dry() };
            let out = run(SR, s, decay * 0.6 + 0.5, click);
            let at = |t: f32| to_db(rms(&out[(t * SR) as usize..((t + 0.3) * SR) as usize]));
            let secs = decay * 0.5;
            let measured = secs * 60.0 / (at(0.2) - at(0.2 + secs));
            println!("size {size} decay {decay} measured {measured:.2}");
            assert!(measured > decay * 0.6 && measured < decay * 1.15, "{decay} s measured {measured}");
        }
    }
}

#[test]
fn shimmer_adds_the_octave_above() {
    let at = |shimmer| {
        let s = Settings { reverb_on: true, reverb_mix: 1.0, shimmer, ..dry() };
        let out = run(SR, s, 5.0, sine(440.0, 0.2));
        let tail = &out[2 * SR as usize..];
        // The slices smear the octave slightly, so look at a small band.
        (-24..=24).map(|k| level_at(tail, 880.0 + k as f32).powi(2)).sum::<f32>().sqrt()
    };
    let gain = to_db(at(0.6)) - to_db(at(0.0));
    println!("octave up by {gain:.1} dB");
    assert!(gain > 20.0, "{gain}");
}

#[test]
fn worst_case_settings_stay_controlled_and_die_away() {
    for sr in [44_100.0, 48_000.0, 96_000.0] {
        let s = Settings {
            input_db: 12.0, output_db: 12.0, amp_on: true, body: 1.0, bass_db: 12.0, mid_db: 12.0, treble_db: 12.0,
            chorus_on: true, chorus_hz: 3.5, chorus_depth: 1.0, chorus_mix: 0.5, chorus_width: 1.0,
            delay_on: true, delay_ms: 20.0, repeats: 0.9, delay_mix: 1.0,
            reverb_on: true, size: 1.0, decay_s: 20.0, tone_hz: 12_000.0, shimmer: 1.0, reverb_mix: 1.0,
        };
        let mut e = Engine::new(sr, &s);
        let mut seed = 1u32;
        for _ in 0..(sr * 5.0) as usize {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let (l, r) = e.process(seed as f32 / u32::MAX as f32 * 2.0 - 1.0);
            assert!(l.abs() <= 1.0 && r.abs() <= 1.0);
        }
        // Normal knobs again: whatever built up must fade out.
        e.set(&Settings::default());
        let tail: Vec<_> = (0..(sr * 20.0) as usize).map(|_| e.process(0.0)).collect();
        let end = to_db(rms(&tail[tail.len() - sr as usize..]));
        assert!(end < -80.0, "{sr}: {end} dB left");
    }
}

#[test]
fn full_shimmer_fades_by_itself() {
    let s = Settings { reverb_on: true, reverb_mix: 1.0, shimmer: 1.0, decay_s: 20.0, size: 0.3, tone_hz: 12_000.0, ..dry() };
    let out = run(SR, s, 60.0, |n| if n < 48_000 { sine(330.0, 0.5)(n) } else { 0.0 });
    let at = |t: usize| to_db(rms(&out[t * 48_000..(t + 2) * 48_000]));
    println!("5 s {:.0} dB, 25 s {:.0} dB, 57 s {:.0} dB", at(5), at(25), at(57));
    assert!(at(57) < at(5) - 30.0);
}

#[test]
fn a_bad_sample_does_not_break_the_sound() {
    let out = run(SR, Settings::default(), 1.0, |n| match n {
        100 => f32::NAN,
        200 => f32::INFINITY,
        _ => 0.1,
    });
    assert!(out.iter().all(|(l, r)| l.is_finite() && r.is_finite()));
}

#[test]
fn turning_knobs_does_not_click() {
    let a = Settings::default();
    let b = Settings { body: 1.0, bass_db: 10.0, treble_db: -10.0, size: 0.1, reverb_mix: 0.9, delay_mix: 0.8, delay_ms: 700.0, shimmer: 0.8, chorus_on: true, chorus_depth: 1.0, chorus_width: 1.0, amp_on: false, ..a };
    let mut e = Engine::new(SR, &a);
    let input = sine(110.0, 0.2);
    let (mut last, mut worst) = (0.0f32, 0.0f32);
    for n in 0..(SR as usize * 4) {
        if n % 256 == 0 {
            e.set(if n / 24_000 % 2 == 0 { &a } else { &b });
        }
        let (l, _) = e.process(input(n));
        worst = worst.max((l - last).abs());
        last = l;
    }
    println!("largest jump {worst}");
    assert!(worst < 0.05, "{worst}");
}

/// Only the delayed copy, on the right, with the guitar alone on the left.
fn copy_only() -> Settings {
    Settings { chorus_on: true, chorus_mix: 0.5, chorus_width: 1.0, chorus_depth: 0.0, ..dry() }
}

#[test]
fn chorus_copy_is_as_late_and_as_dark_as_the_pedal() {
    for sr in [44_100.0, 48_000.0, 192_000.0] {
        let out = run(sr, copy_only(), 0.05, |n| if n == 0 { 0.1 } else { 0.0 });
        let peak = (0..out.len()).max_by(|a, b| out[*a].1.abs().total_cmp(&out[*b].1.abs())).unwrap();
        let ms = peak as f32 / sr * 1000.0;
        println!("{sr} Hz: copy arrives after {ms:.2} ms");
        assert!((4.6..4.95).contains(&ms), "{ms}");
    }
    let level = |hz| to_db(rms_right(&run(SR, copy_only(), 0.5, sine(hz, 0.05))[4800..]) / (0.05 / 2f32.sqrt()));
    for (hz, low, high) in [(100.0, -0.5, 0.5), (1000.0, -1.0, 1.0), (3000.0, -3.0, 2.0), (12_000.0, -90.0, -25.0)] {
        println!("{hz} Hz: {:.1} dB", level(hz));
        assert!((low..high).contains(&level(hz)), "{hz} Hz: {}", level(hz));
    }
}

fn rms_right(x: &[(f32, f32)]) -> f32 {
    (x.iter().map(|(_, r)| r * r).sum::<f32>() / x.len() as f32).sqrt()
}

#[test]
fn chorus_bends_the_pitch_at_the_rate_on_the_knob() {
    let s = Settings { chorus_hz: 1.0, chorus_depth: 1.0, ..copy_only() };
    let out = run(SR, s, 4.0, sine(1000.0, 0.1));
    // Pitch over time, from the spacing of upward zero crossings.
    let r: Vec<f32> = out.iter().map(|x| x.1).collect();
    let mut cross = Vec::new();
    for n in 48_000..r.len() {
        if r[n - 1] < 0.0 && r[n] >= 0.0 {
            cross.push(n as f32 - r[n] / (r[n] - r[n - 1]));
        }
    }
    let cents: Vec<f32> = cross.windows(11).map(|w| 1200.0 * (SR * 10.0 / (w[10] - w[0]) / 1000.0).log2()).collect();
    let (lo, hi) = cents.iter().fold((0.0f32, 0.0f32), |(a, b), c| (a.min(*c), b.max(*c)));
    println!("bends {lo:.1} to {hi:.1} cents");
    assert!(hi > 5.0 && hi < 15.0 && lo < -5.0 && lo > -15.0);
    let mut turns = 0;
    let mut up = cents[0] > 0.0;
    for c in &cents {
        if (up && *c < -2.0) || (!up && *c > 2.0) {
            up = !up;
            turns += 1;
        }
    }
    // Three seconds at 1 Hz is three full cycles, so about six turns.
    assert!((5..=7).contains(&turns), "{turns}");
}

#[test]
fn chorus_keeps_the_volume_about_the_same() {
    let input = |n: usize| [110.0, 247.0, 392.0, 988.0].iter().map(|f| sine(*f, 0.05)(n)).sum::<f32>();
    let plain = rms(&run(SR, dry(), 4.0, input));
    for width in [0.0, 0.5, 1.0] {
        let s = Settings { chorus_on: true, chorus_width: width, ..dry() };
        let change = to_db(rms(&run(SR, s, 4.0, input)) / plain);
        println!("width {width}: {change:.1} dB");
        assert!(change.abs() < 2.5, "{change}");
    }
}
