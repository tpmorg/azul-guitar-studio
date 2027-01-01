# Azul Guitar Studio

![The Azul Guitar Studio window: a brushed-metal panel with wooden sides, level meters, knobs for the amp, synth, chorus, delay and reverb, and a looper](assets/screenshot.png)

An acoustic amp, chorus, delay, reverb and looper for a guitar with a built-in pickup,
plus a quiet flute-like synth tone driven by the guitar's own sound, written in Rust. It is a small, focused alternative to big amp simulators: one signal
path, one window, no menus of models. It is built around a nylon or
acoustic-style guitar with a piezo pickup, plugged into an audio interface.

The same code builds as:

- a standalone Mac app
- a CLAP plugin and a VST3 plugin

## Status and limits

- The standalone app has been played live on an Apple silicon Mac (macOS 14)
  with a Focusrite Scarlett 4i4 3rd Gen. It has not been run on other systems.
- The CLAP and VST3 plugins build, but have not been loaded in a DAW yet.
- The body resonances are starting values. They have not been measured from a
  real guitar or fine-tuned by ear yet.
- The looper is new. It is covered by tests, but has not been played with a real
  guitar yet, and not on stage.
- The synth has been played on one real guitar and is still being tuned by ear. MIDI support has not been started.

## How the sound works

    guitar (mono) -> input level -> amp (+ synth) -> chorus -> delay -> reverb -> looper -> output level -> safety limit -> stereo out

Everything runs one sample at a time in 32-bit float, at whatever sample rate
the device or DAW uses.

### Amp (`dsp/src/amp.rs`)

A pickup under the saddle hears the strings but not the wooden body, so it
sounds bright and slightly plasticky. The amp works against that in four steps:

1. A high-pass filter at 55 Hz removes rumble.
2. A wide cut centred on 2.3 kHz, up to 7 dB, reduces the "quack".
3. Twelve band-pass resonators from 102 Hz to 2.9 kHz run in parallel and are
   added to the signal, imitating the air and top of an acoustic guitar.
4. Bass (160 Hz shelf), mid (750 Hz peak) and treble (3.5 kHz shelf), +/-12 dB.

**Body** controls steps 2 and 3 together. The resonances are typical
textbook-style values, not measurements of a real guitar, and this is not a
model of any specific amp.

### Synth (`dsp/src/synth.rs`)

A soft, flute-like background tone an octave above the guitar, driven by the
guitar's own sound the way a synth pedal is. There is no note detection, no MIDI
and no samples, so there is nothing to trigger. It is off by default.

- **Split:** 54 narrow bands, one per semitone, from low E up.
- **Tone:** each band has its own pure tone that never stops or restarts. It
  leans towards what the band hears, an octave up. When a string dies away, the
  tone holds its pitch while it fades, instead of wobbling.
- **Noise:** the more a band sounds like a steady note, the louder its tone. Pick
  noise and scrapes mostly don't get through.
- **Purity:** a band is held back when there is sound an octave, a twelfth or two
  octaves below it, because that sound has overtones there.
- **Blend** is how loud it is, with the finest control in the low half. **Swell**
  is how slowly it rises and fades.

### Chorus (`dsp/src/chorus.rs`)

Modelled on how the first Boss choruses work, the CE-1 and the CE-2. It is
independent code based on published measurements, not a circuit simulation, and
has not been compared with a real pedal. Boss does not endorse it.

- **Delay:** a copy of the guitar about 4.65 ms late. A triangle wave, 0.3 to
  3.5 Hz, sweeps that from about 3.6 to 6 ms at full depth.
- **Tone:** treble is boosted by about 15 dB before the delay and cut by the
  same amount after it, with a soft limit in between and steep 6.6 kHz filters
  on both sides. That makes the copy darker and slightly rounded.
- **Mix:** 50% is the pedal, with equal parts guitar and copy.
- **Width:** 0% is one shared output like the CE-2. 100% puts the guitar on the
  left and the copy on the right, like the CE-1 in stereo.

### Delay (`dsp/src/delay.rs`)

One delay line per side, 20 to 1200 ms. Each repeat passes through a 3.8 kHz
low-pass filter, so it gets darker like a tape or analog pedal. The right side
runs 11 ms later than the left for width. The line can be read between samples,
so changing the time glides instead of jumping. Switching the delay off stops
feeding it, and the last echoes ring out. The reverb does the same.

### Reverb (`dsp/src/reverb.rs`)

A feedback delay network, in the spirit of large ambient reverb pedals. It is
an original design, not a copy of any product.

- **Diffusion:** four all-pass filters per side smear the sound first.
- **Tank:** eight delay lines feed each other through a Householder matrix, which
  mixes them without adding energy. An all-pass filter inside each line
  multiplies the echoes on every trip.
- **Plate, Hall, Cloud:** the same parts with different proportions. The plate has
  short lines and lets some of the first smear straight through, so it answers at
  once. The cloud has long lines and six more all-pass filters in front, up to
  151 ms each, so it swells in behind the guitar. Changing between them fades out
  and starts empty.
- **Decay:** each line's gain is worked out from its length so the tail falls
  60 dB in the time shown on the knob, 0.3 to 20 seconds.
- **Tone** darkens the tail as it fades. **Low Cut** keeps bass out of the reverb.
- **Pre-delay** holds the reverb back by up to 250 ms, to keep the picking clear.
- **Mod:** the line lengths drift slowly, each at its own pace, by up to 2.2 ms
  either way (more in the cloud). At 0% the tail stands still.
- **Shimmer** (`dsp/src/octave.rs`): the tail is split into semitone bands, each
  is raised an octave by squaring its wave, and the result is fed back in through
  `tanh`. It is eased off in very long tails so that it always dies away.
- **Hold** closes the loop: nothing gets in and nothing is lost, so the tail stays
  while you play over it with a dry guitar.

### Looper (`dsp/src/looper.rs`)

One loop with up to 12 layers, each up to 5 minutes, worked like a looper pedal.
In the app the button is the space bar. The LOOP button in the window does the
same, and is the only one in the plugin, because DAWs use space themselves.

| Do this | When | What happens |
| --- | --- | --- |
| Tap | empty | gets ready, then starts recording with your first note |
| Tap | ready | calls it off |
| Tap | recording | ends the loop and plays it |
| Tap | looping | records a layer on top, for as many rounds as you like |
| Tap | layering | keeps the layer and goes on looping |
| Tap | stopped | plays from the top |
| Esc, STOP, or hold for 0.6 s | any time | stops, and keeps what you were recording |

- **First note:** recording starts when the guitar is clearly louder than what was
  there before, hum included. Turn Input up if soft notes don't start it.
- **Undo** takes off the last layer, one at a time. After **Clear** or **Load** it
  brings the old loop back, until a new one is recorded.
- **Save** writes a 32-bit float stereo WAV that is exactly as long as the loop,
  with the layers mixed together. **Load** reads any WAV, and changes its sample
  rate if needed.
- **Tap or hold:** a hold starts out looking like a tap. Waiting to find out would
  make every loop late, so a tap acts at once, and if it turns into a hold, what
  it started is taken back. A hold never starts a recording or a layer.
- **Timing:** the Mac says when a key was hit, so a loop ends exactly at the tap,
  even if the window is busy. Loops shorter than a quarter of a second are ignored
  as a slip.
- **Sound:** loops are recorded after the effects, but before Volume. A change of
  tone doesn't change the loop. When a recording ends, a copy of the effects plays
  the rest of the reverb into the start of the loop, so it isn't cut off.
- A loop is lost when the app closes or the sample rate changes. Save it first.

### Safety

- Knob changes are smoothed, so turning them doesn't click.
- Invalid input samples are replaced with silence; otherwise they would
  circulate in the reverb forever.
- The output is untouched up to 0.8, then bends smoothly and never passes 1.0.
- All memory is allocated before playing starts. A test fails if the audio
  callback ever allocates, because that can cause dropouts.

## Parameters

| ID | Name | Range | Default |
| --- | --- | --- | --- |
| 0 | Input | Input 1, Input 2, Both | Input 1 |
| 1 | Input Level | -24 to 24 dB | 0 dB |
| 2 | Output Level | -60 to 12 dB | 0 dB |
| 10 | Amp On | on / off | on |
| 11 | Body | 0 to 100 % | 50 % |
| 12 | Bass | -12 to 12 dB | 0 dB |
| 13 | Mid | -12 to 12 dB | 0 dB |
| 14 | Treble | -12 to 12 dB | 0 dB |
| 50 | Synth On | on / off | off |
| 51 | Synth Blend | 0 to 100 % | 40 % |
| 52 | Synth Swell | 0 to 100 % | 15 % |
| 40 | Chorus On | on / off | off |
| 41 | Chorus Rate | 0.3 to 3.5 Hz (log) | 0.8 Hz |
| 42 | Chorus Depth | 0 to 100 % | 50 % |
| 43 | Chorus Mix | 0 to 100 % | 50 % |
| 44 | Chorus Width | 0 to 100 % | 50 % |
| 20 | Delay On | on / off | on |
| 21 | Delay Time | 20 to 1200 ms (log) | 380 ms |
| 22 | Delay Repeats | 0 to 90 % | 30 % |
| 23 | Delay Mix | 0 to 100 % | 15 % |
| 30 | Reverb On | on / off | on |
| 31 | Reverb Size | 0 to 100 % | 70 % |
| 32 | Reverb Decay | 0.3 to 20 s (log) | 4 s |
| 33 | Reverb Tone | 1000 to 12000 Hz (log) | 5000 Hz |
| 34 | Shimmer | 0 to 100 % | 0 % |
| 35 | Reverb Mix | 0 to 100 % | 30 % |
| 36 | Reverb Space | Plate, Hall, Cloud | Hall |
| 37 | Reverb Pre-delay | 0 to 250 ms | 0 ms |
| 38 | Reverb Low Cut | 20 to 800 Hz (log) | 110 Hz |
| 39 | Reverb Mod | 0 to 100 % | 40 % |
| 60 | Reverb Hold | on / off | off |
| 70 | Loop Level | -40 to 6 dB | 0 dB |

The IDs are fixed. Never renumber or reuse one, or saved DAW projects and presets
will load the wrong values.

## How the code is organised

| Path | What it does |
| --- | --- |
| `dsp/` | The sound. A separate crate with no dependencies, so it can move to another plugin toolkit. |
| `dsp/examples/render.rs` | Runs a WAV file, or a built-in demo, through the sound code. |
| `dsp/tests/` | Tests of the sound itself, and of the looper's timing. |
| `src/lib.rs` | Parameters, and the audio callback that feeds the sound code. |
| `src/looper.rs` | Connects the looper to the window, and reads and writes WAV files. |
| `src/keys.rs` | The space bar and Esc, in the Mac app. |
| `src/window.rs` | The window, drawn with egui to look like a 1980 stereo receiver. |
| `assets/fonts/` | Barlow and Michroma, under the SIL Open Font License. |
| `assets/icon.icns` | The app icon, drawn for this project. |
| `assets/screenshot.png` | The picture at the top of this page. |
| `src/main.rs` | Starts the standalone app. |
| `truce.toml` | Plugin names and IDs. |
| `run.sh` | Builds and opens the app. |
| `launch.sh`, `launcher.applescript` | The double-click launcher. |

The app, CLAP and VST3 wrappers come from [truce](https://github.com/truce-audio/truce)
7.0.

## Set up

You need a Mac, Apple's command line tools (`xcode-select --install`) and
[rustup](https://rustup.rs). The project keeps its own Rust (1.95 or later) in
`.toolchain/`, separate from any other Rust on the Mac. Neither `.toolchain/`
nor `target/` is in git.

From the project folder, once:

    export RUSTUP_HOME="$PWD/.toolchain/rustup" CARGO_HOME="$PWD/.toolchain/cargo"
    rustup toolchain install stable --profile minimal --no-self-update
    export PATH="$PWD/target/tools/bin:$(dirname "$(rustup which --toolchain stable cargo)"):$PATH"
    cargo install cargo-truce --version 7.0.2 --locked --root target/tools

`cargo clean` also removes the build tool; repeat the last line to restore it.

## Build and run

    ./run.sh                    # build and open the app
    ./run.sh -- --buffer 64     # ask for less lag

The app is left at `target/bundles/Azul Guitar Studio.app`. When opened directly it starts
with the guitar off, so the laptop's own microphone and speakers don't howl.
Press Cmd+I to turn it on, and pick the audio devices in the menu bar.

### The launcher

The launcher opens the amp on a Scarlett 4i4 with the guitar already on. It has
the same name as the app itself, but lives in the project folder. It isn't in
git; make it with:

    osacompile -o "Azul Guitar Studio.app" launcher.applescript
    cp assets/icon.icns "Azul Guitar Studio.app/Contents/Resources/applet.icns"
    codesign --force --sign - "Azul Guitar Studio.app"

Keep it in this folder and use an alias for the Dock or Desktop. Its settings
are in `launch.sh`. For another interface, change `DEVICE` there. It uses
`--bus-layout 1`, which plays the same stereo sound on outputs 1-2 and 3-4, so
speakers and the 4i4's headphone jack both work. Set `VG_APP` to the path of
another build to open that one instead.

After a rebuild, macOS may ask for microphone access again. Click Allow, then
quit and reopen the app once: it can stay silent if it started before that.

### Plugins

In a terminal with the `export` lines above set:

    cargo truce build --clap --vst3       # into target/bundles/
    cargo truce install --user --clap     # into your user plugin folder

## Try it without a guitar

    cargo run --release -p azul-dsp --example render -- demo out.wav shimmer

Use a WAV path in place of `demo` to process a recording. The last word is one
of `clean`, `plate`, `hall`, `cloud`, `shimmer`, `hold`, `chorus` or `synth`. Use `phrase` in place of `demo` for a
melody that ends on a chord.

## Test

    cargo test --workspace --features rt-paranoid

The tests cover echo timing, reverb decay against the knob, the shimmer octave,
worst-case settings, loop timing to the sample, bad input, clicks, saving and restoring settings, and
memory use while playing.

## No sound?

- **Set the interface to 48 kHz** in Audio MIDI Setup. With a Scarlett 4i4 at
  192 kHz the app received the guitar but nothing was heard; it worked at 48 kHz.
  The app's `--sample-rate` option does not change the interface's own setting.
- **Plug headphones into the interface,** not the Mac.
- **Allow microphone access** for Azul Guitar Studio, then quit and reopen it.
- **Watch the Input meter.** If it doesn't move, try Input 2 and check the gain.

## Licence

This project is open source under the [MIT licence](LICENSE).

The fonts in `assets/fonts/` are under the SIL Open Font License, included
there. The libraries it uses keep their own licences. truce, the app and plugin
toolkit, is under [its own licence](https://github.com/truce-audio/truce/blob/main/LICENSE):
MIT or Apache-2.0, with a restriction on offering truce itself to other
developers as a commercial framework or service. Making and selling plugins
with it is allowed.
