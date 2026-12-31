//! The window: one row of knobs per effect, in the order the sound flows.

use crate::{P, VguitarParams};
use egui::{Color32, CornerRadius, Frame, Margin, RichText, Ui};
use truce_core::editor::PluginContext;
use truce_egui::widgets::{level_meter, param_dropdown, param_knob, param_toggle};

type Ctx = PluginContext<VguitarParams>;

pub const SIZE: (u32, u32) = (476, 446);
const ROW_H: f32 = 104.0;
const AMP: Color32 = Color32::from_rgb(222, 164, 92);
const DELAY: Color32 = Color32::from_rgb(112, 190, 160);
const REVERB: Color32 = Color32::from_rgb(130, 160, 235);

fn row(ui: &mut Ui, ctx: &Ctx, title: &str, color: Color32, on: P, knobs: &[(P, &str)]) {
    Frame::NONE
        .fill(Color32::from_gray(38))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_min_size(egui::vec2(ui.available_width(), ROW_H - 20.0));
            ui.visuals_mut().widgets.active.bg_fill = color;
            ui.horizontal(|ui| {
                ui.allocate_ui(egui::vec2(74.0, ROW_H - 20.0), |ui| {
                    ui.vertical(|ui| {
                        ui.set_min_width(74.0);
                        ui.label(RichText::new(title).size(15.0).strong().color(color));
                        ui.add_space(12.0);
                        param_toggle(ui, ctx, on, "On");
                    });
                });
                for (id, name) in knobs {
                    param_knob(ui, ctx, *id, name);
                }
            });
        });
}

pub fn draw(ui: &mut Ui, ctx: &Ctx) {
    egui::CentralPanel::default()
        .frame(Frame::NONE.fill(Color32::from_gray(26)).inner_margin(12.0))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = egui::vec2(10.0, 10.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("vguitar").size(20.0).strong().color(Color32::WHITE));
                ui.add_space(16.0);
                param_dropdown(ui, ctx, P::Source, "Guitar", 1);
                param_knob(ui, ctx, P::Input, "Input");
                level_meter(ui, ctx, &[P::MeterIn], 80.0);
                ui.add_space(16.0);
                param_knob(ui, ctx, P::Output, "Output");
                level_meter(ui, ctx, &[P::MeterLeft, P::MeterRight], 80.0);
            });
            row(ui, ctx, "Amp", AMP, P::AmpOn, &[
                (P::Body, "Body"),
                (P::Bass, "Bass"),
                (P::Mid, "Mid"),
                (P::Treble, "Treble"),
            ]);
            row(ui, ctx, "Delay", DELAY, P::DelayOn, &[
                (P::Time, "Time"),
                (P::Repeats, "Repeats"),
                (P::DelayMix, "Mix"),
            ]);
            row(ui, ctx, "Reverb", REVERB, P::ReverbOn, &[
                (P::Size, "Size"),
                (P::Decay, "Decay"),
                (P::Tone, "Tone"),
                (P::Shimmer, "Shimmer"),
                (P::ReverbMix, "Mix"),
            ]);
        });
}
