use azul_dsp::{Engine, Settings, Space};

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
            synth_on: true, synth_blend: 1.0, synth_swell: 0.0,
            chorus_on: true, chorus_hz: 3.5, chorus_depth: 1.0, chorus_mix: 0.5, chorus_width: 1.0,
            delay_on: true, delay_ms: 20.0, repeats: 0.9, delay_mix: 1.0,
            reverb_on: true, size: 1.0, decay_s: 20.0, tone_hz: 12_000.0, shimmer: 1.0, reverb_mix: 1.0,
            loop_db: 0.0,
            space: Space::Cloud, pre_ms: 250.0, low_cut_hz: 20.0, modulation: 1.0, hold: false,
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

fn full_shimmer_fades(space: Space, size: f32) {
    let s = Settings { shimmer: 1.0, decay_s: 20.0, size, tone_hz: 12_000.0, ..only_reverb(space) };
    let out = run(SR, s, 60.0, |n| if n < 48_000 { sine(330.0, 0.5)(n) } else { 0.0 });
    let at = |t: usize| to_db(rms(&out[t * 48_000..(t + 2) * 48_000]));
    println!("{space:?} {size}: 5 s {:.0} dB, 25 s {:.0} dB, 57 s {:.0} dB", at(5), at(25), at(57));
    assert!(at(57) < at(5) - 30.0);
}

#[test]
fn full_shimmer_fades_in_a_plate() {
    full_shimmer_fades(Space::Plate, 0.0);
}

#[test]
fn full_shimmer_fades_in_a_hall() {
    full_shimmer_fades(Space::Hall, 0.3);
}

#[test]
fn full_shimmer_fades_in_a_cloud() {
    full_shimmer_fades(Space::Cloud, 1.0);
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

/// A plucked string: every overtone fades at its own speed. Starts at `from` seconds.
fn pluck(hz: f32, from: f32, n: usize) -> f32 {
    let t = n as f32 / SR - from;
    if t < 0.0 {
        return 0.0;
    }
    let attack = (t / 0.002).min(1.0);
    (1..=10)
        .map(|k| {
            let k = k as f32;
            (std::f32::consts::TAU * (hz * k * t).fract()).sin() * (-t * (0.6 + 0.5 * k)).exp() / k.powf(1.2)
        })
        .sum::<f32>()
        * attack
        * 0.15
}

/// The synth alone: the sound with it, minus the sound without it.
fn synth_only(secs: f32, input: impl Fn(usize) -> f32) -> Vec<f32> {
    let s = Settings { synth_on: true, synth_blend: 1.0, ..dry() };
    let with = run(SR, s, secs, &input);
    let without = run(SR, dry(), secs, &input);
    with.iter().zip(&without).map(|(a, b)| a.0 - b.0).collect()
}

fn loudness(x: &[f32]) -> f32 {
    to_db((x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt())
}

#[test]
fn synth_is_a_clean_octave_above_and_quick() {
    for hz in [82.41, 110.0, 146.83, 190.0, 246.94, 329.63, 440.0, 659.26, 987.77, 1318.5] {
        let out = synth_only(1.2, |n| pluck(hz, 0.1, n));
        let part: Vec<_> = out[19_200..43_200].iter().map(|x| (*x, 0.0)).collect();
        let at = |ratio: f32| to_db(level_at(&part, hz * ratio));
        let near = |c: i32| level_at(&part, 2.0 * hz * (c as f32 / 1200.0).exp2());
        let cents = (-10..=10).map(|c| c * 5).max_by(|a, b| near(*a).total_cmp(&near(*b))).unwrap();
        let later = loudness(&out[24_000..28_800]);
        let start = (4_800..24_000).step_by(48).find(|n| loudness(&out[*n..n + 480]) > later - 6.0).unwrap();
        let ms = (start - 4_800) as f32 / 48.0;
        println!("{hz:7.1} Hz: {cents:+} cents, half level after {ms:.0} ms, next tone {:.0} dB", at(4.0) - at(2.0));
        assert!(cents.abs() <= 5 && ms < 45.0);
        assert!(at(4.0) < at(2.0) - 12.0 && at(1.0) < at(2.0) - 20.0 && at(3.0) < at(2.0) - 20.0);
    }
}

#[test]
fn synth_never_drops_out_in_a_line() {
    // Eight notes, each still ringing when the next one starts.
    let notes = [220.0, 246.94, 261.63, 329.63, 293.66, 440.0, 392.0, 330.0];
    let out = synth_only(1.3, |n| {
        let t = n as f32 / SR;
        notes
            .iter()
            .enumerate()
            .map(|(i, hz)| pluck(*hz, i as f32 * 0.15, n) * (-(t - i as f32 * 0.15 - 0.25).max(0.0) * 45.0).exp())
            .sum()
    });
    let levels: Vec<f32> = out[12_000..].chunks(1_200).map(loudness).collect();
    let (low, high) = levels.iter().fold((0.0f32, -200.0f32), |(a, b), x| (a.min(*x), b.max(*x)));
    println!("between {low:.0} and {high:.0} dB");
    assert!(high - low < 12.0);
}

/// What made the first versions sound like bad triggering: a level that keeps
/// jumping while a real, slightly messy note is held.
#[test]
fn synth_holds_steady_on_a_messy_note() {
    let hiss = |n: usize| ((n as u32).wrapping_mul(2_654_435_761) ^ 0x5bd1) as f32 / u32::MAX as f32 - 0.5;
    for hz in [98.0, 293.66, 587.33] {
        let input = move |n: usize| {
            let t = n as f32 / SR - 0.1;
            // The note, pick noise, open strings humming along, and hiss.
            let pick = if t > 0.0 { hiss(n) * 0.2 * (-t * 250.0).exp() } else { 0.0 };
            let hum: f32 = [82.41, 110.0, 146.83, 196.0].iter().map(|o| pluck(o * 1.001, 0.1, n)).sum();
            pluck(hz, 0.1, n) + pick + hum * 0.03 + hiss(n) * 0.001
        };
        let s = Settings { synth_on: true, synth_blend: 1.0, ..dry() };
        let (with, without) = (run(SR, s, 1.6, input), run(SR, dry(), 1.6, input));
        let out: Vec<f32> = with.iter().zip(&without).map(|(a, b)| a.0 - b.0).skip(24_000).collect();
        let steps: Vec<f32> = out.chunks(720).map(loudness).collect();
        let jump = steps.windows(2).map(|w| (w[1] - w[0]).abs()).sum::<f32>() / (steps.len() - 1) as f32;
        println!("{hz}: level moves {jump:.2} dB every 15 ms");
        assert!(jump < 0.5, "{jump}");
    }
}

#[test]
fn synth_plays_chords_and_ignores_silence() {
    for chord in [&[196.0, 246.94, 293.66][..], &[329.63, 392.0], &[110.0, 164.81, 277.18]] {
        let out = synth_only(1.5, |n| chord.iter().map(|hz| pluck(*hz, 0.1, n)).sum::<f32>() * 0.6);
        let part: Vec<_> = out[24_000..].iter().map(|x| (*x, 0.0)).collect();
        let quietest = chord.iter().map(|hz| to_db(level_at(&part, 2.0 * hz))).fold(0.0, f32::min);
        // Doubling two notes in one band would also make their sum.
        let wrong = chord.windows(2).map(|w| to_db(level_at(&part, w[0] + w[1]))).fold(-200.0, f32::max);
        println!("{chord:?}: quietest note {quietest:.0} dB, loudest wrong one {wrong:.0} dB");
        assert!(wrong < quietest - 5.0);
    }
    assert!(loudness(&synth_only(0.5, |_| 0.0)) < -150.0);
}

#[test]
fn synth_starts_out_quiet() {
    let input = |n| pluck(330.0, 0.1, n);
    let guitar = rms(&run(SR, dry(), 1.0, input)[9_600..]);
    let with = run(SR, Settings { synth_on: true, ..dry() }, 1.0, input);
    let extra: Vec<f32> = with.iter().enumerate().skip(9_600).map(|(n, x)| x.0 - input(n)).collect();
    let under = loudness(&extra) - to_db(guitar);
    println!("{under:.1} dB against the guitar");
    assert!((-20.0..-6.0).contains(&under), "{under}");
}

#[test]
fn switching_the_synth_does_not_click() {
    // A click is a sudden jump that neither a steady synth nor none has.
    let jump = |blend_a: f32, on_a: bool, on_b: bool| {
        let s = |on| Settings { synth_on: on, synth_blend: blend_a, ..dry() };
        let mut e = Engine::new(SR, &s(on_a));
        let input = sine(330.0, 0.2);
        let (mut last, mut worst) = (0.0f32, 0.0f32);
        for n in 0..96_000 {
            if n % 256 == 0 {
                e.set(&s(if n / 12_000 % 2 == 0 { on_a } else { on_b }));
            }
            let (l, _) = e.process(input(n));
            worst = worst.max((l - last).abs());
            last = l;
        }
        worst
    };
    let (steady, switched) = (jump(1.0, true, true), jump(1.0, true, false));
    println!("largest jump {steady} steady, {switched} switched");
    assert!(switched < steady * 1.1);
}

const SPACES: [Space; 3] = [Space::Plate, Space::Hall, Space::Cloud];

fn only_reverb(space: Space) -> Settings {
    Settings { reverb_on: true, reverb_mix: 1.0, space, ..dry() }
}

#[test]
fn plate_answers_at_once_and_cloud_swells_in() {
    // When a tenth of the energy of the first two seconds has arrived.
    let soon = SPACES.map(|space| {
        let out = run(SR, only_reverb(space), 2.0, click);
        let energy: Vec<f32> = out.iter().skip(1).map(|(l, r)| l * l + r * r).collect();
        let total: f32 = energy.iter().sum();
        let mut sum = 0.0;
        energy.iter().position(|e| { sum += e; sum > total * 0.1 }).unwrap() as f32 / SR * 1000.0
    });
    println!("first tenth of the tail after {soon:.0?} ms");
    assert!(soon[0] < soon[1] && soon[1] * 2.0 < soon[2], "{soon:?}");
}

#[test]
fn the_spaces_are_about_equally_loud() {
    let loud = SPACES.map(|space| {
        let out = run(SR, only_reverb(space), 6.0, |n| pluck(196.0 * (1.0 + (n / 24_000 % 4) as f32 * 0.26), 0.0, n % 24_000));
        to_db(rms(&out[2 * SR as usize..]))
    });
    println!("{loud:.1?} dB");
    assert!(loud.iter().all(|x| (x - loud[1]).abs() < 1.5), "{loud:?}");
}

#[test]
fn pre_delay_waits() {
    let first = |pre_ms| {
        let s = Settings { pre_ms, ..only_reverb(Space::Plate) };
        run(SR, s, 0.5, click).iter().skip(1).position(|x| x.0.abs() > 1e-4).unwrap() as f32
    };
    let late = first(100.0) - first(0.0);
    assert!((late - 4800.0).abs() < 3.0, "{late}");
}

#[test]
fn hold_keeps_the_tail_and_lets_nothing_in() {
    for space in SPACES {
        let s = Settings { shimmer: 0.5, ..only_reverb(space) };
        let mut e = Engine::new(SR, &s);
        let note = sine(330.0, 0.3);
        let mut out = Vec::new();
        for n in 0..(SR as usize * 34) {
            if n == 48_000 {
                e.set(&Settings { hold: true, ..s });
            }
            // A second, different note after the tail is held must not get in.
            let x = if n < 60_000 { note(n) } else if n < 20 * 48_000 { sine(523.0, 0.3)(n) } else { 0.0 };
            out.push(e.process(x));
        }
        let at = |t: usize| &out[t * 48_000..(t + 2) * 48_000];
        let (early, late) = (to_db(rms(at(2))), to_db(rms(at(32))));
        println!("{space:?}: {early:.1} dB held, {late:.1} dB half a minute later");
        assert!((early - late).abs() < 0.5 && early > -45.0);
        e.set(&s);
        let tail: Vec<_> = (0..SR as usize * 12).map(|_| e.process(0.0)).collect();
        assert!(to_db(rms(&tail[SR as usize * 11..])) < late - 40.0);
    }
}

#[test]
fn hold_never_keeps_silence() {
    // Hold is already on when the app opens, and again when the space changes.
    let s = Settings { hold: true, ..only_reverb(Space::Hall) };
    let mut e = Engine::new(SR, &s);
    let note = sine(330.0, 0.3);
    for space in SPACES {
        let s = Settings { space, ..s };
        let out: Vec<_> = (0..SR as usize * 4).map(|n| {
            if n % 256 == 0 {
                e.set(&s);
            }
            e.process(note(n))
        }).collect();
        assert!(to_db(rms(&out[SR as usize * 3..])) > -40.0, "{space:?} is silent");
    }
}

#[test]
fn changing_space_does_not_click() {
    let mut e = Engine::new(SR, &only_reverb(Space::Hall));
    let input = sine(110.0, 0.2);
    let (mut last, mut worst) = (0.0f32, 0.0f32);
    for n in 0..(SR as usize * 6) {
        if n % 256 == 0 {
            e.set(&only_reverb(SPACES[n / 40_000 % 3]));
        }
        let (l, _) = e.process(input(n));
        worst = worst.max((l - last).abs());
        last = l;
    }
    println!("largest jump {worst}");
    assert!(worst < 0.05, "{worst}");
}

#[test]
fn hold_lets_go_when_the_reverb_is_switched_off() {
    let s = only_reverb(Space::Hall);
    let mut e = Engine::new(SR, &s);
    let note = sine(330.0, 0.3);
    let mut out = Vec::new();
    for n in 0..(SR as usize * 12) {
        match n / 48_000 {
            0 => e.set(&s),
            1 => e.set(&Settings { hold: true, ..s }),
            2..=7 => e.set(&Settings { hold: true, reverb_on: false, ..s }),
            _ => e.set(&Settings { hold: true, ..s }),
        }
        out.push(e.process(note(n)));
    }
    assert!(to_db(rms(&out[SR as usize * 11..])) > -40.0, "the reverb came back silent");
}
