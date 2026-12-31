//! Play a WAV through the sound code:
//! cargo run --release -p vguitar-dsp --example render -- in.wav out.wav [clean|room|hall|shimmer|chorus]
//! With `demo` as the input it makes its own plucked notes.

use vguitar_dsp::{Engine, Settings};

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

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [input, output, rest @ ..] = &args[..] else {
        eprintln!("usage: render <in.wav|demo> <out.wav> [clean|room|hall|shimmer|chorus]");
        std::process::exit(2);
    };
    let (guitar, sr) = if input == "demo" {
        demo()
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
    let d = Settings::default();
    let s = match rest.first().map_or("hall", String::as_str) {
        "clean" => Settings { delay_on: false, reverb_on: false, body: 0.0, amp_on: false, ..d },
        "room" => Settings { delay_on: false, size: 0.1, decay_s: 1.2, reverb_mix: 0.2, ..d },
        "shimmer" => Settings { size: 1.0, decay_s: 8.0, shimmer: 0.6, reverb_mix: 0.5, ..d },
        "chorus" => Settings { chorus_on: true, delay_on: false, size: 0.4, decay_s: 1.8, reverb_mix: 0.15, ..d },
        _ => d,
    };
    let mut e = Engine::new(sr as f32, &s);
    let spec = hound::WavSpec { channels: 2, sample_rate: sr, bits_per_sample: 24, sample_format: hound::SampleFormat::Int };
    let mut w = hound::WavWriter::create(output, spec).expect("can't create the output");
    let started = std::time::Instant::now();
    let tail = sr as usize * 4;
    let out: Vec<_> = guitar.iter().copied().chain(std::iter::repeat_n(0.0, tail)).map(|x| e.process(x)).collect();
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
