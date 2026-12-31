//! Knobs, window and plugin wiring. The sound itself is in `dsp/`.

mod window;

use std::sync::Arc;

use VguitarParamsParamId as P;
use truce::prelude::*;
use truce_egui::EguiEditor;
use vguitar_dsp::{Engine, Settings};

#[derive(ParamEnum)]
pub enum Input {
    #[name = "Input 1"]
    One,
    #[name = "Input 2"]
    Two,
    #[name = "Both"]
    Both,
}

// Ids are fixed so that saved Reaper projects survive later changes.
// Never reuse or renumber one.
#[derive(Params)]
pub struct VguitarParams {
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
    #[param(id = 31, name = "Reverb Size", group = "Reverb", range = "linear(0, 1)", default = 0.7, unit = "%")]
    pub size: FloatParam,
    #[param(id = 32, name = "Reverb Decay", group = "Reverb", range = "log(0.3, 20)", default = 4.0, unit = "s")]
    pub decay: FloatParam,
    #[param(id = 33, name = "Reverb Tone", group = "Reverb", range = "log(1000, 12000)", default = 5000.0, unit = "Hz")]
    pub tone: FloatParam,
    #[param(id = 34, name = "Shimmer", group = "Reverb", range = "linear(0, 1)", default = 0.0, unit = "%")]
    pub shimmer: FloatParam,
    #[param(id = 35, name = "Reverb Mix", group = "Reverb", range = "linear(0, 1)", default = 0.3, unit = "%")]
    pub reverb_mix: FloatParam,

    #[meter]
    pub meter_in: MeterSlot,
    #[meter]
    pub meter_left: MeterSlot,
    #[meter]
    pub meter_right: MeterSlot,
}

impl VguitarParams {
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
            delay_on: self.delay_on.value(),
            delay_ms: v(&self.time),
            repeats: v(&self.repeats),
            delay_mix: v(&self.delay_mix),
            reverb_on: self.reverb_on.value(),
            size: v(&self.size),
            decay_s: v(&self.decay),
            tone_hz: v(&self.tone),
            shimmer: v(&self.shimmer),
            reverb_mix: v(&self.reverb_mix),
        }
    }
}

pub struct Vguitar;

pub struct State {
    engine: Engine,
    sample_rate: f64,
}

impl Default for State {
    fn default() -> Self {
        Self { engine: Engine::new(48_000.0, &Settings::default()), sample_rate: 48_000.0 }
    }
}

impl PluginLogic for Vguitar {
    type Params = VguitarParams;
    type DspState = State;

    fn reset(state: &mut State, params: &VguitarParams, config: &AudioConfig) {
        state.sample_rate = config.sample_rate;
        state.engine = Engine::new(config.sample_rate as f32, &params.settings());
    }

    fn process(
        state: &mut State,
        params: &VguitarParams,
        buffer: &mut AudioBuffer,
        _events: &EventList,
        context: &mut ProcessContext,
    ) -> ProcessStatus {
        state.engine.set(&params.settings());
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
                buffer.output(0)[i] = l;
                buffer.output(1)[i] = r;
            } else if outputs == 1 {
                buffer.output(0)[i] = (l + r) * 0.5;
            }
        }
        context.set_meter(P::MeterIn, peak);
        if outputs >= 2 {
            context.set_meter(P::MeterLeft, buffer.output_peak(0));
            context.set_meter(P::MeterRight, buffer.output_peak(1));
        }
        ProcessStatus::Normal
    }

    /// Lets a DAW keep rendering after the last note until the reverb is gone.
    fn tail(state: &State) -> u32 {
        (state.sample_rate * 20.0) as u32
    }

    fn editor(params: Arc<VguitarParams>) -> Box<dyn Editor> {
        EguiEditor::new(params, window::SIZE, window::draw)
            .with_visuals(truce_egui::theme::dark())
            .with_font(truce_font::JETBRAINS_MONO)
            .into_editor()
    }
}

truce::plugin! {
    logic: Vguitar,
    params: VguitarParams,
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

    /// Run with `cargo test --features rt-paranoid`; allocating memory while
    /// playing can cause dropouts.
    #[test]
    fn never_allocates_while_playing() {
        truce_test::assert_no_audio_alloc(|| {
            let _ = driver!(Plugin)
                .duration(Duration::from_millis(500))
                .input(InputSource::Constant(0.3))
                .run();
        });
    }
}
