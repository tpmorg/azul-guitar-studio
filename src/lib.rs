//! Knobs, window and plugin wiring. The sound itself is in `dsp/`.

#[cfg(all(target_os = "macos", feature = "standalone", not(any(feature = "clap", feature = "vst3"))))]
mod keys;
mod looper;
mod window;

use std::sync::Arc;
use std::time::Instant;

use AzulParamsParamId as P;
use truce::prelude::*;
use truce_egui::EguiEditor;
use azul_dsp::{Engine, Mode, Settings};

#[derive(ParamEnum)]
pub enum Input {
    #[name = "Input 1"]
    One,
    #[name = "Input 2"]
    Two,
    #[name = "Both"]
    Both,
}

#[derive(ParamEnum)]
pub enum Space {
    Plate,
    Hall,
    Cloud,
}

// Ids are fixed so that saved Reaper projects survive later changes.
// Never reuse or renumber one.
#[derive(Params)]
pub struct AzulParams {
    #[param(id = 0, name = "Input", default = 0)]
    pub source: EnumParam<Input>,
    #[param(id = 1, name = "Input Level", range = "linear(-24, 24)", default = 0.0, unit = "dB")]
    pub input: FloatParam,
    #[param(id = 2, name = "Output Level", range = "linear(-60, 12)", default = 0.0, unit = "dB")]
    pub output: FloatParam,

    #[param(id = 10, name = "Amp On", group = "Amp", default = true)]
    pub amp_on: BoolParam,
    #[param(id = 11, name = "Body", group = "Amp", range = "linear(0, 1)", default = 0.5, unit = "%")]
    pub body: FloatParam,
    #[param(id = 12, name = "Bass", group = "Amp", range = "linear(-12, 12)", default = 0.0, unit = "dB")]
    pub bass: FloatParam,
    #[param(id = 13, name = "Mid", group = "Amp", range = "linear(-12, 12)", default = 0.0, unit = "dB")]
    pub mid: FloatParam,
    #[param(id = 14, name = "Treble", group = "Amp", range = "linear(-12, 12)", default = 0.0, unit = "dB")]
    pub treble: FloatParam,

    #[param(id = 50, name = "Synth On", group = "Synth", default = false)]
    pub synth_on: BoolParam,
    #[param(id = 51, name = "Synth Blend", group = "Synth", range = "linear(0, 1)", default = 0.4, unit = "%")]
    pub synth_blend: FloatParam,
    #[param(id = 52, name = "Synth Swell", group = "Synth", range = "linear(0, 1)", default = 0.15, unit = "%")]
    pub synth_swell: FloatParam,

    #[param(id = 40, name = "Chorus On", group = "Chorus", default = false)]
    pub chorus_on: BoolParam,
    #[param(id = 41, name = "Chorus Rate", group = "Chorus", range = "log(0.3, 3.5)", default = 0.8, unit = "Hz", format = "slow_hz")]
    pub chorus_rate: FloatParam,
    #[param(id = 42, name = "Chorus Depth", group = "Chorus", range = "linear(0, 1)", default = 0.5, unit = "%")]
    pub chorus_depth: FloatParam,
    #[param(id = 43, name = "Chorus Mix", group = "Chorus", range = "linear(0, 1)", default = 0.5, unit = "%")]
    pub chorus_mix: FloatParam,
    #[param(id = 44, name = "Chorus Width", group = "Chorus", range = "linear(0, 1)", default = 0.5, unit = "%")]
    pub chorus_width: FloatParam,

    #[param(id = 20, name = "Delay On", group = "Delay", default = true)]
    pub delay_on: BoolParam,
    #[param(id = 21, name = "Delay Time", group = "Delay", range = "log(20, 1200)", default = 380.0, unit = "ms")]
    pub time: FloatParam,
    #[param(id = 22, name = "Delay Repeats", group = "Delay", range = "linear(0, 0.9)", default = 0.3, unit = "%")]
    pub repeats: FloatParam,
    #[param(id = 23, name = "Delay Mix", group = "Delay", range = "linear(0, 1)", default = 0.15, unit = "%")]
    pub delay_mix: FloatParam,

    #[param(id = 30, name = "Reverb On", group = "Reverb", default = true)]
    pub reverb_on: BoolParam,
    #[param(id = 36, name = "Reverb Space", group = "Reverb", default = 1)]
    pub space: EnumParam<Space>,
    #[param(id = 37, name = "Reverb Pre-delay", group = "Reverb", range = "linear(0, 250)", default = 0.0, unit = "ms")]
    pub pre_delay: FloatParam,
    #[param(id = 31, name = "Reverb Size", group = "Reverb", range = "linear(0, 1)", default = 0.7, unit = "%")]
    pub size: FloatParam,
    #[param(id = 32, name = "Reverb Decay", group = "Reverb", range = "log(0.3, 20)", default = 4.0, unit = "s")]
    pub decay: FloatParam,
    #[param(id = 33, name = "Reverb Tone", group = "Reverb", range = "log(1000, 12000)", default = 5000.0, unit = "Hz")]
    pub tone: FloatParam,
    #[param(id = 38, name = "Reverb Low Cut", group = "Reverb", range = "log(20, 800)", default = 110.0, unit = "Hz")]
    pub low_cut: FloatParam,
    #[param(id = 39, name = "Reverb Mod", group = "Reverb", range = "linear(0, 1)", default = 0.4, unit = "%")]
    pub modulation: FloatParam,
    #[param(id = 34, name = "Shimmer", group = "Reverb", range = "linear(0, 1)", default = 0.0, unit = "%")]
    pub shimmer: FloatParam,
    #[param(id = 35, name = "Reverb Mix", group = "Reverb", range = "linear(0, 1)", default = 0.3, unit = "%")]
    pub reverb_mix: FloatParam,
    #[param(id = 60, name = "Reverb Hold", group = "Reverb", default = false)]
    pub hold: BoolParam,

    #[param(id = 70, name = "Loop Level", group = "Looper", range = "linear(-40, 6)", default = 0.0, unit = "dB")]
    pub loop_level: FloatParam,

    /// Not a setting: how the window talks to the looper.
    #[skip]
    pub looper: looper::Link,

    #[meter]
    pub meter_in: MeterSlot,
    #[meter]
    pub meter_left: MeterSlot,
    #[meter]
    pub meter_right: MeterSlot,
}

impl AzulParams {
    /// The toolkit rounds Hz to whole numbers, which hides most of this knob.
    fn slow_hz(&self, hz: f64) -> String {
        format!("{hz:.2} Hz")
    }

    fn settings(&self) -> Settings {
        let v = |p: &FloatParam| p.raw_target() as f32;
        Settings {
            input_db: v(&self.input),
            output_db: v(&self.output),
            amp_on: self.amp_on.value(),
            body: v(&self.body),
            bass_db: v(&self.bass),
            mid_db: v(&self.mid),
            treble_db: v(&self.treble),
            synth_on: self.synth_on.value(),
            synth_blend: v(&self.synth_blend),
            synth_swell: v(&self.synth_swell),
            chorus_on: self.chorus_on.value(),
            chorus_hz: v(&self.chorus_rate),
            chorus_depth: v(&self.chorus_depth),
            chorus_mix: v(&self.chorus_mix),
            chorus_width: v(&self.chorus_width),
            delay_on: self.delay_on.value(),
            delay_ms: v(&self.time),
            repeats: v(&self.repeats),
            delay_mix: v(&self.delay_mix),
            reverb_on: self.reverb_on.value(),
            space: match self.space.value() {
                Space::Plate => azul_dsp::Space::Plate,
                Space::Hall => azul_dsp::Space::Hall,
                Space::Cloud => azul_dsp::Space::Cloud,
            },
            pre_ms: v(&self.pre_delay),
            size: v(&self.size),
            decay_s: v(&self.decay),
            tone_hz: v(&self.tone),
            low_cut_hz: v(&self.low_cut),
            modulation: v(&self.modulation),
            shimmer: v(&self.shimmer),
            hold: self.hold.value(),
            reverb_mix: v(&self.reverb_mix),
            loop_db: v(&self.loop_level),
        }
    }
}

pub struct Azul;

pub struct State {
    engine: Engine,
    sample_rate: f64,
    /// When the looper's button went down.
    down: Option<Instant>,
}

impl Default for State {
    fn default() -> Self {
        Self { engine: Engine::new(48_000.0, &Settings::default()), sample_rate: 48_000.0, down: None }
    }
}

impl PluginLogic for Azul {
    type Params = AzulParams;
    type DspState = State;

    /// The app gets a second layout with the same stereo pair on outputs 1-2
    /// and 3-4, so that an interface like the Scarlett 4i4 plays it from the
    /// speakers and the headphone jack alike. DAWs only see plain stereo.
    fn bus_layouts() -> Vec<BusLayout> {
        let mut layouts = vec![BusLayout::stereo()];
        if cfg!(not(any(feature = "clap", feature = "vst3"))) {
            layouts.push(
                BusLayout::new()
                    .with_input("Guitar", ChannelConfig::Stereo)
                    .with_output("Both pairs", ChannelConfig::Custom(4)),
            );
        }
        layouts
    }

    fn reset(state: &mut State, params: &AzulParams, config: &AudioConfig) {
        state.sample_rate = config.sample_rate;
        state.engine.reset(config.sample_rate as f32, &params.settings());
        params.looper.prepare(&state.engine, config.sample_rate);
    }

    fn process(
        state: &mut State,
        params: &AzulParams,
        buffer: &mut AudioBuffer,
        _events: &EventList,
        context: &mut ProcessContext,
    ) -> ProcessStatus {
        state.engine.set(&params.settings());
        params.looper.serve(&mut state.engine, &mut state.down);
        let (inputs, outputs) = (buffer.num_input_channels(), buffer.num_output_channels());
        // With only one channel coming in, every choice means that channel.
        let (first, second) = match params.source.value() {
            _ if inputs < 2 => (0, None),
            Input::One => (0, None),
            Input::Two => (1, None),
            Input::Both => (0, Some(1)),
        };
        let mut peak = 0.0f32;
        for i in 0..buffer.num_samples() {
            let mut x = if inputs > 0 { buffer.input(first)[i] } else { 0.0 };
            if let Some(ch) = second {
                x += buffer.input(ch)[i];
            }
            peak = peak.max(x.abs());
            let (l, r) = state.engine.process(x);
            if outputs >= 2 {
                for ch in 0..outputs {
                    buffer.output(ch)[i] = if ch % 2 == 0 { l } else { r };
                }
            } else if outputs == 1 {
                buffer.output(0)[i] = (l + r) * 0.5;
            }
        }
        params.looper.return_memory(&mut state.engine);
        params.looper.publish(&state.engine);
        context.set_meter(P::MeterIn, peak);
        if outputs >= 2 {
            context.set_meter(P::MeterLeft, buffer.output_peak(0));
            context.set_meter(P::MeterRight, buffer.output_peak(1));
        }
        ProcessStatus::Normal
    }

    /// Lets a DAW keep rendering after the last note until the reverb is gone.
    fn tail(state: &State) -> u32 {
        if matches!(state.engine.looper.mode(), Mode::Playing | Mode::Layering) {
            return u32::MAX;
        }
        (state.sample_rate * 20.0) as u32
    }

    fn editor(params: Arc<AzulParams>) -> Box<dyn Editor> {
        EguiEditor::new(params, window::SIZE, window::draw)
            .with_visuals(truce_egui::theme::dark())
            .with_font(window::TEXT_FONT)
            .into_editor()
    }
}

truce::plugin! {
    logic: Azul,
    params: AzulParams,
}

truce::enable_rt_paranoid!();

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use truce_test::{InputSource, assertions, driver};

    #[test]
    fn basics() {
        truce_test::assert_valid_info::<Plugin>();
        truce_test::assert_has_editor::<Plugin>();
        truce_test::assert_state_round_trip::<Plugin>();
    }

    #[test]
    fn makes_sound() {
        let result = driver!(Plugin)
            .duration(Duration::from_millis(500))
            .input(InputSource::Constant(0.3))
            .run();
        assertions::assert_nonzero(&result);
        assertions::assert_no_nans(&result);
    }

    #[test]
    fn four_outputs_carry_the_same_stereo_pair_twice() {
        let out = driver!(Plugin)
            .channels(4)
            .duration(Duration::from_millis(500))
            .input(InputSource::Constant(0.3))
            .run()
            .output;
        assert_eq!(out.len(), 4);
        assert!(out[0] == out[2] && out[1] == out[3], "the pairs differ");
        assert!(out[0] != out[1], "left and right are the same");
    }

    /// Run with `cargo test --features rt-paranoid`; allocating memory while
    /// playing can cause dropouts.
    #[test]
    fn never_allocates_while_playing() {
        truce_test::assert_no_audio_alloc(|| {
            let _ = driver!(Plugin)
                .duration(Duration::from_millis(500))
                .input(InputSource::Constant(0.3))
                .set_param(P::SynthOn, 1.0)
                .set_param(P::Space, 1.0)
                .set_param(P::Shimmer, 0.5)
                .run();
        });
    }

    /// The same while another thread works the looper's buttons.
    #[test]
    fn the_looper_never_allocates_or_frees_while_playing() {
        use azul_dsp::Mode;
        let (send, done) = std::sync::mpsc::channel();
        truce_test::assert_realtime_clean(|| {
            let _ = driver!(Plugin)
                .duration(Duration::from_secs(12))
                .input(InputSource::Constant(0.1))
                .setup(move |plugin, _| {
                    let params = plugin.params_arc();
                    std::thread::spawn(move || {
                        let l = &params.looper;
                        let wait = |ready: &dyn Fn(looper::Status) -> bool| {
                            while !ready(l.status()) {
                                std::thread::sleep(Duration::from_micros(200));
                            }
                        };
                        let tap = || {
                            l.press(Instant::now());
                            l.release(Instant::now());
                        };
                        tap();
                        wait(&|s| s.mode == Mode::Recording && s.length > 0.5);
                        tap();
                        wait(&|s| s.mode == Mode::Playing);
                        tap();
                        wait(&|s| s.mode == Mode::Layering);
                        tap();
                        wait(&|s| s.layers == 2);
                        l.undo();
                        wait(&|s| s.layers == 1);
                        l.clear();
                        wait(&|s| s.mode == Mode::Empty);
                        l.undo();
                        wait(&|s| s.mode == Mode::Stopped);
                        send.send(()).unwrap();
                    });
                })
                .run();
        });
        done.try_recv().expect("the buttons were not all used in time");
    }

    /// Draws the window to a picture to look at:
    /// `cargo test -- --ignored`, then open target/screenshots/window.png.
    /// It always "fails", because there is no older picture to compare with.
    #[test]
    #[ignore = "makes a picture instead of checking anything"]
    fn picture() {
        truce_test::screenshot!(Plugin, "target/window.png")
            .set_param(P::ChorusOn, 1.0)
            .set_param(P::SynthOn, 1.0)
            .set_param(P::DelayOn, 0.0)
            .set_param(P::Space, 1.0)
            .run();
    }
}
