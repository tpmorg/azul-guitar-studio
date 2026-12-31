//! Play a WAV through the sound code:
//! cargo run --release -p azul-dsp --example render -- in.wav out.wav [clean|plate|hall|cloud|shimmer|hold|chorus|synth]
//! With `demo` as the input it makes its own plucked notes, with `phrase` a melody and a chord.

use azul_dsp::{Engine, Settings, Space};

/// A rough plucked string, only good enough to hear the effects working.
fn demo() -> (Vec<f32>, u32) {
    let sr = 48_000;
    let mut out = vec![0.0; sr * 12];
    let mut seed = 7u32;
    let notes = [82.41, 123.47, 164.81, 207.65, 246.94, 329.63, 246.94, 207.65];
    for i in 0..16 {
        let start = i * sr / 2;
        let mut string: Vec<f32> = (0..(sr as f32 / notes[i % 8]) as usize)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed as f32 / u32::MAX as f32 - 0.5) * 0.5
            })
            .collect();
        let len = string.len();
        for (n, o) in out[start..].iter_mut().take(sr * 3).enumerate() {
            let (a, b) = (string[n % len], string[(n + 1) % len]);
            *o += a;
            string[n % len] = (a + b) * 0.4985;
        }
    }
    (out, sr as u32)
}

/// A made-up melody with vibrato, ending on a chord. Not a real guitar either.
fn phrase() -> (Vec<f32>, u32) {
    const SR: f32 = 48_000.0;
    // MIDI note, start and length in beats, how hard it is picked.
    let notes = [
        (62, 0.0, 0.5, 0.7), (66, 0.5, 0.5, 0.75), (69, 1.0, 0.5, 0.8), (73, 1.5, 1.5, 1.0),
        (71, 3.0, 0.5, 0.8), (69, 3.5, 0.5, 0.7), (71, 4.0, 2.0, 0.9),
        (67, 6.0, 0.5, 0.7), (71, 6.5, 0.5, 0.8), (74, 7.0, 0.5, 0.9), (78, 7.5, 1.5, 1.0),
        (76, 9.0, 0.5, 0.8), (74, 9.5, 0.5, 0.75), (69, 10.0, 3.0, 0.9),
        (50, 13.5, 4.0, 0.5), (57, 13.55, 4.0, 0.5), (62, 13.6, 4.0, 0.5), (66, 13.65, 4.0, 0.5), (73, 13.7, 4.0, 0.5),
    ];
    let beat = 0.6 * SR;
    let mut out = vec![0.0; (17.5 * beat) as usize];
    let mut seed = 7u32;
    for (key, start, len, hard) in notes {
        let hz = 440.0 * ((key as f32 - 69.0) / 12.0).exp2();
        let (from, len) = ((start * beat) as usize, len * beat / SR);
        let mut phase = 0.0f32;
        let mut thump = 0.0;
        for (n, o) in out[from..].iter_mut().enumerate() {
            let t = n as f32 / SR;
            // The finger lifts at the end of the note.
            let held = (-(t - len).max(0.0) * 45.0).exp();
            if held < 1e-3 {
                break;
            }
            let wobble = 0.0045 * ((t - 0.35) * 3.0).clamp(0.0, 1.0) * (t * 5.2 * std::f32::consts::TAU).sin();
            phase = (phase + hz * (1.0 + wobble) / SR).fract();
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            thump += (seed as f32 / u32::MAX as f32 - 0.5 - thump) * 0.25;
            let string: f32 = (1..=16)
                .map(|k| {
                    let k = k as f32;
                    let plucked = (k * std::f32::consts::PI * 0.19).sin().abs() / k.powf(1.35 - 0.3 * hard);
                    plucked * (phase * k * std::f32::consts::TAU).sin() * (-t * (0.7 + hz / 500.0 + 0.45 * k)).exp()
                })
                .sum();
            *o += (string + thump * 0.8 * (-t * 160.0).exp()) * (t / 0.0015).min(1.0) * held * hard * 0.32;
        }
    }
    (out, SR as u32)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [input, output, rest @ ..] = &args[..] else {
        eprintln!("usage: render <in.wav|demo|phrase> <out.wav> [clean|plate|hall|cloud|shimmer|hold|chorus|synth]");
        std::process::exit(2);
    };
    let (guitar, sr) = if input == "demo" {
        demo()
    } else if input == "phrase" {
        phrase()
    } else {
        let mut w = hound::WavReader::open(input).expect("can't open the input");
        let spec = w.spec();
        let all: Vec<f32> = match spec.sample_format {
            hound::SampleFormat::Float => w.samples::<f32>().map(Result::unwrap).collect(),
            hound::SampleFormat::Int => {
                let top = (1i64 << (spec.bits_per_sample - 1)) as f32;
                w.samples::<i32>().map(|s| s.unwrap() as f32 / top).collect()
            }
        };
        (all.into_iter().step_by(spec.channels as usize).collect(), spec.sample_rate)
    };
    let choice = rest.first().map_or("hall", String::as_str);
    // For `hold`: the last few seconds first, held, with the start played over it.
    let first = 5 * sr as usize;
    let (guitar, hold_at) = if choice == "hold" {
        let from = guitar.len().saturating_sub(first / 2);
        let mut both = guitar[from..].to_vec();
        both.resize(first, 0.0);
        both.extend(&guitar[..from]);
        (both, first / 2)
    } else {
        (guitar, usize::MAX)
    };
    let d = Settings::default();
    let s = match choice {
        "clean" => Settings { delay_on: false, reverb_on: false, body: 0.0, amp_on: false, ..d },
        "plate" => Settings { delay_on: false, space: Space::Plate, size: 0.6, decay_s: 2.2, tone_hz: 7000.0, reverb_mix: 0.3, ..d },
        "cloud" => Settings { delay_on: false, space: Space::Cloud, size: 0.7, decay_s: 9.0, modulation: 0.6, reverb_mix: 0.45, ..d },
        "shimmer" => Settings { delay_on: false, space: Space::Cloud, size: 0.8, decay_s: 9.0, modulation: 0.6, shimmer: 0.6, reverb_mix: 0.45, ..d },
        "hold" => Settings { delay_on: false, space: Space::Cloud, size: 0.7, decay_s: 9.0, modulation: 0.6, reverb_mix: 0.4, ..d },
        "chorus" => Settings { chorus_on: true, delay_on: false, size: 0.4, decay_s: 1.8, reverb_mix: 0.15, ..d },
        "synth" => Settings { synth_on: true, ..d },
        _ => Settings { delay_on: false, ..d },
    };
    let mut e = Engine::new(sr as f32, &s);
    let spec = hound::WavSpec { channels: 2, sample_rate: sr, bits_per_sample: 24, sample_format: hound::SampleFormat::Int };
    let mut w = hound::WavWriter::create(output, spec).expect("can't create the output");
    let started = std::time::Instant::now();
    let tail = sr as usize * 4;
    let out: Vec<_> = guitar.iter().copied().chain(std::iter::repeat_n(0.0, tail)).enumerate().map(|(n, x)| {
        if n == hold_at {
            e.set(&Settings { hold: true, ..s });
        }
        e.process(x)
    }).collect();
    let took = started.elapsed().as_secs_f32();
    let secs = out.len() as f32 / sr as f32;
    let peak = out.iter().fold(0.0f32, |m, x| m.max(x.0.abs()).max(x.1.abs()));
    for (l, r) in out {
        for v in [l, r] {
            w.write_sample((v * 8_388_607.0) as i32).unwrap();
        }
    }
    w.finalize().unwrap();
    println!("{secs:.0} s of audio, peak {peak:.2}, used {:.1}% of real time", took / secs * 100.0);
}
